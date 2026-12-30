//! Execution: the task runners (parallel, sequential, sub-agent, external
//! cli/cloud backends).

use super::*;

use std::collections::{HashMap, HashSet};

// ─── Execution ────────────────────────────────────────────────────────────────

pub(crate) async fn execute_tasks(
    app: &AppHandle,
    client: &Client,
    config: &AppConfig,
    session_id: &str,
    agents: &[SubAgent],
    tasks: Vec<Task>,
    workspace_dir: PathBuf,
    exchange: Option<exchange::ExchangeArea>,
    skill_access_root: Option<PathBuf>,
    use_parallel: bool,
    max_concurrent: usize,
    max_per_agent: usize,
    cancelled: &Arc<AtomicBool>,
    mbus: Option<Arc<mbus::MissionBus>>,
    schedule_rx: tokio::sync::mpsc::UnboundedReceiver<ScheduleCommand>,
) -> Vec<TaskResult> {
    if use_parallel {
        execute_parallel(
            app,
            client,
            config,
            session_id,
            agents,
            tasks,
            workspace_dir,
            exchange,
            skill_access_root,
            max_concurrent,
            max_per_agent,
            cancelled,
            mbus,
            schedule_rx,
        )
        .await
    } else {
        execute_sequential(
            app,
            client,
            config,
            session_id,
            agents,
            tasks,
            workspace_dir,
            exchange,
            skill_access_root,
            cancelled,
            mbus,
        )
        .await
    }
}

/// Reports a task that never ran. The mission row (if any) is closed so the
/// monitor cannot keep showing it as running, and the UI gets a neutral event
/// instead of a silent gap.
pub(crate) fn finish_skipped(
    app: &AppHandle,
    session_id: &str,
    mbus: Option<&mbus::MissionBus>,
    result: &TaskResult,
) {
    close_mission(app, &result.task_id, "stopped");
    if let Some(bus) = mbus {
        bus.mark_skipped(result);
    }
    crate::events::emit(
        &app,
        crate::events::AGENT_TASK_SKIPPED,
        crate::events::AgentTaskSkipped {
            task_id: result.task_id.clone(),
            session_id: session_id.to_string(),
            agent_id: result.agent_id.clone(),
            agent_name: result.agent_name.clone(),
            reason: result.content.clone(),
        },
    );
}

// ─── Scheduling ───────────────────────────────────────────────────────────────

/// Upward rank over the dependency graph with unit task weights:
/// `priority(task) = 1 + max(priority(successor))`, leaves = 1. It is the
/// number of tasks on the longest chain that still run after `task`, so a
/// longer critical path starts first. A plan without dependencies gives every
/// task rank 1, which falls back to plan order.
pub(crate) fn task_priorities(tasks: &[Task]) -> HashMap<String, usize> {
    let index: HashMap<&str, usize> = tasks
        .iter()
        .enumerate()
        .map(|(position, task)| (task.id.as_str(), position))
        .collect();
    // successors[i] = tasks that depend on tasks[i].
    let mut successors: Vec<Vec<usize>> = vec![Vec::new(); tasks.len()];
    for (position, task) in tasks.iter().enumerate() {
        for dependency in &task.dependencies {
            if let Some(&dep) = index.get(dependency.as_str()) {
                successors[dep].push(position);
            }
        }
    }
    fn rank(
        position: usize,
        successors: &[Vec<usize>],
        memo: &mut [usize],
        on_path: &mut [bool],
    ) -> usize {
        if memo[position] != 0 {
            return memo[position];
        }
        if on_path[position] {
            // A cycle the planner validation missed: stop instead of recursing
            // forever (the scheduler still reports the cycle as skipped).
            return 1;
        }
        on_path[position] = true;
        let longest_child = successors[position]
            .iter()
            .map(|&child| rank(child, successors, memo, on_path))
            .max()
            .unwrap_or(0);
        on_path[position] = false;
        memo[position] = 1 + longest_child;
        memo[position]
    }
    let mut memo = vec![0usize; tasks.len()];
    let mut on_path = vec![false; tasks.len()];
    tasks
        .iter()
        .enumerate()
        .map(|(position, task)| {
            (
                task.id.clone(),
                rank(position, &successors, &mut memo, &mut on_path),
            )
        })
        .collect()
}

/// Deterministic order for the ready set: higher upward rank first, ties keep
/// plan order.
pub(crate) fn order_ready(
    priorities: &HashMap<String, usize>,
    plan_index: &HashMap<String, usize>,
    ready: Vec<Task>,
) -> Vec<Task> {
    let mut ready = ready;
    ready.sort_by_key(|task| {
        (
            std::cmp::Reverse(*priorities.get(&task.id).unwrap_or(&1)),
            *plan_index.get(&task.id).unwrap_or(&usize::MAX),
        )
    });
    ready
}

/// Pure scheduling state for the parallel executor. `settled` = a result
/// exists (success or error, the latter still lets dependents run, as before);
/// `blocked` = the task never produced a result, so every task depending on it
/// is skipped instead of waiting forever. The async loop only spawns the
/// tasks this returns and feeds their outcomes back, which is what lets the
/// executor react to one completion instead of draining a whole batch.
/// `running` / `running_by_agent` track the instances it started, so the
/// optional per-agent cap defers a task without blocking other agents' work.
pub(crate) struct DagSchedule {
    /// Every task the graph has ever known, in plan order plus additions —
    /// kept so adding a task can recompute the upward ranks of its ancestors.
    tasks_ever: Vec<Task>,
    pending: Vec<Task>,
    settled: HashSet<String>,
    blocked: HashSet<String>,
    plan_index: HashMap<String, usize>,
    priorities: HashMap<String, usize>,
    agent_of: HashMap<String, String>,
    running: HashSet<String>,
    running_by_agent: HashMap<String, usize>,
    max_per_agent: usize,
}

/// A runtime scheduling command a planner sends while the executor runs
/// (`mbus` actions `add_task` / `cancel_task`). The parallel executor receives
/// them on its command channel between completion events.
#[derive(Debug)]
pub(crate) enum ScheduleCommand {
    /// Extend the live graph with a task. The scheduler validates it against
    /// the current graph (id, cap, dependencies) and schedules it like any
    /// pending task.
    Add(Task),
    /// Never start a pending task. Its dependents cascade to skipped; a task
    /// that already started is left alone (`end_task` is the graceful way to
    /// finish a running one).
    Cancel { task_id: String },
}

impl DagSchedule {
    /// `max_per_agent` caps how many tasks of one agent may run at once;
    /// `0` means no per-agent cap (the same agent can run multiple instances,
    /// bounded only by the global concurrency slots).
    pub(crate) fn new(tasks: Vec<Task>, max_per_agent: usize) -> Self {
        let tasks_ever = tasks.clone();
        let plan_index = tasks
            .iter()
            .enumerate()
            .map(|(position, task)| (task.id.clone(), position))
            .collect();
        let priorities = task_priorities(&tasks);
        let agent_of = tasks
            .iter()
            .map(|task| (task.id.clone(), task.agent_id.clone()))
            .collect();
        Self {
            tasks_ever,
            pending: tasks,
            settled: HashSet::new(),
            blocked: HashSet::new(),
            plan_index,
            priorities,
            agent_of,
            running: HashSet::new(),
            running_by_agent: HashMap::new(),
            max_per_agent,
        }
    }

    /// A success or error result: dependents may run, and the task stops
    /// counting against its agent's concurrency cap.
    pub(crate) fn settle(&mut self, task_id: &str) {
        self.settled.insert(task_id.to_string());
        self.release(task_id);
    }

    /// The task never produced a result (skipped, stopped, or panicked without
    /// one): dependents must be skipped instead of waiting forever. Its slot
    /// is released as well, so the cap cannot leak on a failed instance.
    pub(crate) fn block(&mut self, task_id: &str) {
        self.blocked.insert(task_id.to_string());
        self.release(task_id);
    }

    /// A task left the running set: drop it from the per-agent occupancy.
    /// Keyed by the `running` set so a second call for the same task cannot
    /// free another instance's slot.
    fn release(&mut self, task_id: &str) {
        if self.running.remove(task_id) {
            if let Some(agent_id) = self.agent_of.get(task_id) {
                let busy = self.running_by_agent.entry(agent_id.clone()).or_insert(0);
                *busy = busy.saturating_sub(1);
            }
        }
    }

    /// Extend the live graph (`mbus` `add_task`). Rejected — with the task
    /// handed back so the caller can report it skipped — when the id is
    /// already used or the mission has reached [`MAX_PLAN_TASKS`]. Unknown
    /// dependencies are dropped (the bus validation already filtered them);
    /// the graph stays closed, so an added task can never form a cycle. A task
    /// depending on an already-blocked one is cleaned up by the next cascade
    /// pass before anything is taken.
    pub(crate) fn add_task(&mut self, task: Task) -> Result<(), (Task, String)> {
        if task.id.trim().is_empty() {
            return Err((task, "task id is empty".to_string()));
        }
        if self.plan_index.contains_key(&task.id) {
            let reason = format!("task id '{}' is already used by this mission", task.id);
            return Err((task, reason));
        }
        if self.plan_index.len() >= super::MAX_PLAN_TASKS {
            return Err((
                task,
                format!(
                    "the mission already has {} tasks (max {})",
                    self.plan_index.len(),
                    super::MAX_PLAN_TASKS
                ),
            ));
        }
        let mut task = task;
        task.dependencies
            .retain(|dep| dep != &task.id && self.plan_index.contains_key(dep));
        let position = self.tasks_ever.len();
        self.plan_index.insert(task.id.clone(), position);
        self.agent_of.insert(task.id.clone(), task.agent_id.clone());
        self.tasks_ever.push(task.clone());
        self.priorities = task_priorities(&self.tasks_ever);
        self.pending.push(task);
        Ok(())
    }

    /// Cancel a task that has not started yet (`mbus` `cancel_task`): take it
    /// out of `pending` and block it, so its dependents cascade to skipped.
    /// `None` when the task is not pending any more — already running (or
    /// finished), which a cancel must never interrupt; `end_task` is the
    /// graceful way to finish a running task.
    pub(crate) fn cancel_pending(&mut self, task_id: &str) -> Option<Task> {
        let position = self.pending.iter().position(|task| task.id == task_id)?;
        let task = self.pending.remove(position);
        self.blocked.insert(task.id.clone());
        Some(task)
    }

    /// Tasks that can never run because a dependency is blocked, with the
    /// blocked dependency ids. Cascades to a fixpoint: skipping one task can
    /// invalidate a whole dependency chain, and those tasks must not be
    /// scheduled at all. Removes them from `pending`.
    pub(crate) fn take_cascade_skips(&mut self) -> Vec<(Task, Vec<String>)> {
        let mut skipped = Vec::new();
        loop {
            let newly: Vec<Task> = self
                .pending
                .iter()
                .filter(|task| {
                    task.dependencies
                        .iter()
                        .any(|dep| self.blocked.contains(dep))
                })
                .cloned()
                .collect();
            if newly.is_empty() {
                break;
            }
            for task in newly {
                let missing: Vec<String> = task
                    .dependencies
                    .iter()
                    .filter(|dep| self.blocked.contains(*dep))
                    .cloned()
                    .collect();
                self.pending.retain(|candidate| candidate.id != task.id);
                self.blocked.insert(task.id.clone());
                skipped.push((task, missing));
            }
        }
        skipped
    }

    /// Up to `slots` tasks whose dependencies have all settled, highest
    /// priority first, skipping any whose agent is already at `max_per_agent`
    /// running instances (a skipped task stays pending for the next event;
    /// another agent's task still fills the slot). Takes the started tasks
    /// out of `pending` and counts them against their agents.
    pub(crate) fn take_ready(&mut self, slots: usize) -> Vec<Task> {
        if slots == 0 {
            return Vec::new();
        }
        let ready: Vec<Task> = self
            .pending
            .iter()
            .filter(|task| {
                task.dependencies
                    .iter()
                    .all(|dep| self.settled.contains(dep))
            })
            .cloned()
            .collect();
        let ordered = order_ready(&self.priorities, &self.plan_index, ready);
        let mut started: Vec<Task> = Vec::new();
        for task in ordered {
            if started.len() == slots {
                break;
            }
            if self.max_per_agent > 0 {
                let busy = self
                    .running_by_agent
                    .get(&task.agent_id)
                    .copied()
                    .unwrap_or(0);
                if busy >= self.max_per_agent {
                    continue;
                }
            }
            self.running.insert(task.id.clone());
            *self
                .running_by_agent
                .entry(task.agent_id.clone())
                .or_insert(0) += 1;
            self.pending.retain(|candidate| candidate.id != task.id);
            started.push(task);
        }
        started
    }

    /// Remaining tasks that can never become ready (a cycle the planner
    /// validation missed), with the dependencies that never settled. Drains
    /// `pending`: the mission never hangs and never drops tasks silently.
    pub(crate) fn drain_unresolvable(&mut self) -> Vec<(Task, Vec<String>)> {
        self.pending
            .drain(..)
            .map(|task| {
                let missing: Vec<String> = task
                    .dependencies
                    .iter()
                    .filter(|dep| !self.settled.contains(*dep))
                    .cloned()
                    .collect();
                (task, missing)
            })
            .collect()
    }

    /// Tasks that never started (Stop pressed, or the plan finished).
    pub(crate) fn remaining(&self) -> Vec<Task> {
        self.pending.clone()
    }
}

/// Apply one runtime schedule command to the live graph and report anything
/// that can never run. A task the bus accepted can still be rejected here
/// (duplicate id, task cap): it is reported skipped so its bus peer reaches a
/// terminal state instead of staying "pending" forever.
fn apply_schedule_command(
    command: ScheduleCommand,
    schedule: &mut DagSchedule,
    results: &mut Vec<TaskResult>,
    app: &AppHandle,
    session_id: &str,
    mbus: Option<&mbus::MissionBus>,
) {
    match command {
        ScheduleCommand::Add(task) => {
            if let Err((task, reason)) = schedule.add_task(task) {
                let result = TaskResult::skipped(&task, &task.agent_id, reason);
                finish_skipped(app, session_id, mbus, &result);
                results.push(result);
            }
        }
        ScheduleCommand::Cancel { task_id } => match schedule.cancel_pending(&task_id) {
            Some(task) => {
                let result =
                    TaskResult::skipped(&task, &task.agent_id, "cancelled by the planner");
                finish_skipped(app, session_id, mbus, &result);
                results.push(result);
            }
            None => log_agent_event(
                app,
                "WARN",
                format!(
                    "mission planner cancel_task('{task_id}'): task is not pending any more (already started or finished); ignored"
                ),
            ),
        },
    }
}

pub(crate) async fn execute_parallel(
    app: &AppHandle,
    client: &Client,
    config: &AppConfig,
    session_id: &str,
    agents: &[SubAgent],
    tasks: Vec<Task>,
    workspace_dir: PathBuf,
    exchange: Option<exchange::ExchangeArea>,
    skill_access_root: Option<PathBuf>,
    max_concurrent: usize,
    max_per_agent: usize,
    cancelled: &Arc<AtomicBool>,
    mbus: Option<Arc<mbus::MissionBus>>,
    mut schedule_rx: tokio::sync::mpsc::UnboundedReceiver<ScheduleCommand>,
) -> Vec<TaskResult> {
    use tokio::task::JoinSet;

    let mut results: Vec<TaskResult> = Vec::new();

    // Whole-plan pre-flight: an unknown agent can never run. Report it here
    // rather than letting its dependents deadlock on a missing result.
    let mut runnable: Vec<Task> = Vec::new();
    let mut unavailable: Vec<String> = Vec::new();
    for task in tasks {
        if agents.iter().any(|agent| agent.id == task.agent_id) {
            runnable.push(task);
        } else {
            let result = TaskResult::skipped(
                &task,
                &task.agent_id,
                format!("agent '{}' is not available", task.agent_id),
            );
            finish_skipped(app, session_id, mbus.as_deref(), &result);
            unavailable.push(result.task_id.clone());
            results.push(result);
        }
    }

    let mut schedule = DagSchedule::new(runnable, max_per_agent);
    for task_id in &unavailable {
        schedule.block(task_id);
    }

    let limit = max_concurrent.max(1);
    // One long-lived set for the whole mission: a completing task frees its
    // slot immediately instead of waiting for the rest of a batch.
    let mut running: JoinSet<TaskResult> = JoinSet::new();
    // Maps each spawned job to its task so an aborted or panicked job can
    // be attributed and reported instead of silently dropping its result.
    let mut spawned_jobs: HashMap<tokio::task::Id, (String, String, String)> = HashMap::new();
    let mut active = 0usize;
    let mut stopping = false;
    // Flipped off once the command channel has no sender left (bus missing or
    // never attached): the wait below then only watches completions.
    let mut commands_open = true;

    loop {
        if !stopping && cancelled.load(Ordering::SeqCst) {
            stopping = true;
        }

        // Runtime planner commands (`mbus` add_task / cancel_task): drain what
        // arrived since the last event, then refill slots below. A task added
        // here is pending for the same cascade/fill pass as a planned one.
        while let Ok(command) = schedule_rx.try_recv() {
            apply_schedule_command(
                command,
                &mut schedule,
                &mut results,
                app,
                session_id,
                mbus.as_deref(),
            );
        }

        if !stopping {
            // Cascade skips to a fixpoint: skipping one task can invalidate a
            // whole dependency chain, and those tasks must not be scheduled.
            for (task, missing) in schedule.take_cascade_skips() {
                let result = TaskResult::skipped(
                    &task,
                    &task.agent_id,
                    format!("skipped because {} did not run", missing.join(", ")),
                );
                finish_skipped(app, session_id, mbus.as_deref(), &result);
                results.push(result);
            }

            // Event-driven fill: the highest-priority ready tasks take every
            // free slot. A completion is its own event below, so a dependency
            // that settles early starts at once, with no wave barrier waiting
            // for the slowest task of a batch.
            let slots = limit.saturating_sub(active);
            for task in schedule.take_ready(slots) {
                let Some(agent) = agents.iter().find(|a| a.id == task.agent_id).cloned() else {
                    // Pre-flight already handled this; keep the guard cheap.
                    let result = TaskResult::skipped(
                        &task,
                        &task.agent_id,
                        format!("agent '{}' is not available", task.agent_id),
                    );
                    finish_skipped(app, session_id, mbus.as_deref(), &result);
                    schedule.block(&result.task_id);
                    results.push(result);
                    continue;
                };

                let app_c = app.clone();
                let client_c = client.clone();
                let config_c = config.clone();
                let session_id_c = session_id.to_string();
                let task_c = task.clone();
                let wd_c = workspace_dir.clone();
                let exchange_c = exchange.clone();
                let skill_roots_c = skill_access_root.clone();
                // Arc snapshot of the app-global cancel flag: the spawned job
                // and every sub-agent inside it observe the same flag, so Stop
                // tears down mid-flight agents instead of only skipping future
                // tasks.
                let cancelled_c = cancelled.clone();
                let is_cancelled = cancelled.load(Ordering::SeqCst);
                let mbus_c = mbus.clone();
                let job_meta = (task.id.clone(), agent.id.clone(), agent.name.clone());

                let handle = running.spawn(async move {
                    if is_cancelled {
                        return TaskResult::skipped(&task_c, &agent.name, "cancelled by user");
                    }
                    run_sub_agent(
                        &app_c,
                        &client_c,
                        &config_c,
                        &session_id_c,
                        &agent,
                        &task_c,
                        wd_c,
                        exchange_c.as_ref(),
                        skill_roots_c,
                        cancelled_c,
                        mbus_c,
                    )
                    .await
                });
                spawned_jobs.insert(handle.id(), job_meta);
                active += 1;
            }
        }

        if active == 0 {
            if !stopping {
                // Only reachable with a cycle the planner validation missed:
                // never hang the mission and never drop tasks silently.
                for (task, missing) in schedule.drain_unresolvable() {
                    let reason = if missing.is_empty() {
                        "dependencies could not be satisfied".to_string()
                    } else {
                        format!(
                            "dependencies could not be satisfied: {}",
                            missing.join(", ")
                        )
                    };
                    let result = TaskResult::skipped(&task, &task.agent_id, reason);
                    finish_skipped(app, session_id, mbus.as_deref(), &result);
                    results.push(result);
                }
            }
            break;
        }

        // One completion is one scheduling event. While Stop is pressed this
        // still drains whatever is already running (the running sub-agents
        // observe the flag), then the tail below reports what never started.
        // A planner command arriving in between is an event too: apply it and
        // loop back so an added task can take a free slot at once.
        let joined = if commands_open {
            tokio::select! {
                command = schedule_rx.recv() => {
                    match command {
                        Some(command) => {
                            apply_schedule_command(
                                command,
                                &mut schedule,
                                &mut results,
                                app,
                                session_id,
                                mbus.as_deref(),
                            );
                            continue;
                        }
                        None => {
                            commands_open = false;
                            continue;
                        }
                    }
                }
                joined = running.join_next() => joined,
            }
        } else {
            running.join_next().await
        };
        let Some(joined) = joined else {
            break;
        };
        active -= 1;

        match joined {
            Ok(res) => {
                // Only a real outcome satisfies a dependency; a stopped
                // or skipped run must cascade instead.
                if matches!(res.status.as_str(), "success" | "error") {
                    schedule.settle(&res.task_id);
                } else {
                    // A pre-cancelled slot returns "skipped" without going
                    // through `run_sub_agent`, so it still needs its UI event.
                    if res.status == "skipped" {
                        finish_skipped(app, session_id, mbus.as_deref(), &res);
                    }
                    schedule.block(&res.task_id);
                }
                spawned_jobs.retain(|_, meta| meta.0 != res.task_id);
                results.push(res);
            }
            Err(err) => {
                // A panicked or aborted job must not take down the rest of
                // the mission: report it as an error result and mark it as
                // finished so dependent tasks can still run.
                let (task_id, agent_id, agent_name) =
                    spawned_jobs.remove(&err.id()).unwrap_or_else(|| {
                        (
                            "unknown-task".to_string(),
                            "unknown-agent".to_string(),
                            "unknown-agent".to_string(),
                        )
                    });
                let reason = if err.is_panic() {
                    "panicked"
                } else {
                    "was aborted"
                };
                let result = TaskResult {
                    task_id,
                    agent_id,
                    agent_name,
                    status: "error".to_string(),
                    content: format!("Sub-agent task {reason}: {err}"),
                    tool_calls_count: 0,
                    tokens_used: 0,
                };
                // task_id == mission_id: never leave a panicked mission
                // behind in the "running" state.
                close_mission(app, &result.task_id, "failed");
                if let Some(bus) = &mbus {
                    bus.finish_task(&result);
                }
                crate::events::emit(
                    &app,
                    crate::events::AGENT_TASK_ERROR,
                    crate::events::AgentTaskError {
                        task_id: result.task_id.clone(),
                        session_id: session_id.to_string(),
                        agent_id: result.agent_id.clone(),
                        error: result.content.clone(),
                    },
                );
                schedule.settle(&result.task_id);
                results.push(result);
            }
        }
    }

    // Stop pressed: everything that never started is still reported.
    if cancelled.load(Ordering::SeqCst) {
        for task in schedule.remaining() {
            let result = TaskResult::skipped(&task, &task.agent_id, "cancelled by user");
            finish_skipped(app, session_id, mbus.as_deref(), &result);
            results.push(result);
        }
    }

    results
}

pub(crate) async fn execute_sequential(
    app: &AppHandle,
    client: &Client,
    config: &AppConfig,
    session_id: &str,
    agents: &[SubAgent],
    tasks: Vec<Task>,
    workspace_dir: PathBuf,
    exchange: Option<exchange::ExchangeArea>,
    skill_access_root: Option<PathBuf>,
    cancelled: &Arc<AtomicBool>,
    mbus: Option<Arc<mbus::MissionBus>>,
) -> Vec<TaskResult> {
    let mut results = Vec::new();
    // Sequential mode never reorders by dependency, but a task whose dependency
    // was skipped still cannot produce a correct result.
    let mut blocked: HashSet<String> = HashSet::new();

    for task in tasks {
        if cancelled.load(Ordering::SeqCst) {
            let result = TaskResult::skipped(&task, &task.agent_id, "cancelled by user");
            finish_skipped(app, session_id, mbus.as_deref(), &result);
            results.push(result);
            continue;
        }

        let missing: Vec<&str> = task
            .dependencies
            .iter()
            .filter(|dep| blocked.contains(*dep))
            .map(|dep| dep.as_str())
            .collect();
        if !missing.is_empty() {
            let result = TaskResult::skipped(
                &task,
                &task.agent_id,
                format!("skipped because {} did not run", missing.join(", ")),
            );
            finish_skipped(app, session_id, mbus.as_deref(), &result);
            blocked.insert(task.id.clone());
            results.push(result);
            continue;
        }

        let agent = match agents.iter().find(|a| a.id == task.agent_id) {
            Some(agent) => agent,
            None => {
                let result = TaskResult::skipped(
                    &task,
                    &task.agent_id,
                    format!("agent '{}' is not available", task.agent_id),
                );
                finish_skipped(app, session_id, mbus.as_deref(), &result);
                blocked.insert(task.id.clone());
                results.push(result);
                continue;
            }
        };

        let res = run_sub_agent(
            app,
            client,
            config,
            session_id,
            agent,
            &task,
            workspace_dir.clone(),
            exchange.as_ref(),
            skill_access_root.clone(),
            cancelled.clone(),
            mbus.clone(),
        )
        .await;
        if !matches!(res.status.as_str(), "success" | "error") {
            blocked.insert(res.task_id.clone());
        }
        results.push(res);
    }
    results
}

// ─── Sub-agent loop ───────────────────────────────────────────────────────────

pub async fn run_sub_agent(
    app: &AppHandle,
    client: &Client,
    config: &AppConfig,
    session_id: &str,
    agent: &SubAgent,
    task: &Task,
    workspace_dir: PathBuf,
    exchange: Option<&exchange::ExchangeArea>,
    skill_access_root: Option<PathBuf>,
    cancelled: Arc<AtomicBool>,
    mbus: Option<Arc<mbus::MissionBus>>,
) -> TaskResult {
    // One instance of this agent holds a place while it runs. The gate is
    // process-wide, so `max_per_agent` caps planner-dispatched tasks and a
    // parallel `call_subagent` round that starts several instances of the same
    // agent with one rule. `0` = no cap: acquiring never waits. A stop pressed
    // while waiting reports the task skipped — the agent never starts.
    let max_per_agent = load_agents_config(&app.state::<AppState>().agents_config_path)
        .orchestration
        .max_per_agent;
    let Some(_agent_slot) = agent_slots()
        .acquire(&agent.id, max_per_agent, cancelled.as_ref())
        .await
    else {
        return TaskResult::skipped(task, &agent.name, "cancelled by user");
    };

    let mission_id = mission_id_for_task(task).to_string();
    let agent_type = normalize_agent_type(&agent.agent_type);
    // `llm` tasks are running as soon as their loop starts. External agents are
    // marked running after their prompt absorbed the pre-start inbox, so the
    // planner can still reach a task that was dispatched but not launched yet.
    if agent_type == AGENT_TYPE_LLM {
        if let Some(bus) = &mbus {
            bus.mark_running(&task.id);
        }
    }

    // Resolve the task's working directory once, before anything starts. It is
    // supplied per delegation (planner / `call_subagent`) and never by the
    // agent definition, so one agent can work on different projects. The path
    // is sandboxed to the workspace and created when it does not exist yet; a
    // bad path fails the task with a message the caller can act on instead of
    // silently running somewhere else.
    let task_cwd = match resolve_task_cwd(task.cwd.as_deref(), &workspace_dir) {
        Ok(cwd) => cwd,
        Err(err) => {
            crate::events::emit(
                &app,
                crate::events::AGENT_TASK_START,
                crate::events::AgentTaskStart {
                    task_id: task.id.clone(),
                    session_id: session_id.to_string(),
                    agent_id: agent.id.clone(),
                    agent_name: agent.name.clone(),
                    description: task.description.clone(),
                    cwd: task.cwd.clone(),
                },
            );
            crate::events::emit(
                &app,
                crate::events::AGENT_TASK_ERROR,
                crate::events::AgentTaskError {
                    task_id: task.id.clone(),
                    session_id: session_id.to_string(),
                    agent_id: agent.id.clone(),
                    error: err.to_string(),
                },
            );
            let result = TaskResult {
                task_id: task.id.clone(),
                agent_id: agent.id.clone(),
                agent_name: agent.name.clone(),
                status: "error".to_string(),
                content: format!("Error: {err}"),
                tool_calls_count: 0,
                tokens_used: 0,
            };
            if let Some(bus) = &mbus {
                bus.finish_task(&result);
            }
            return result;
        }
    };

    let result = match agent_type.as_str() {
        AGENT_TYPE_CLI => {
            run_external_agent(
                app,
                agent,
                task,
                session_id,
                task_cwd,
                &workspace_dir,
                exchange,
                ExternalBackend::Cli,
                cancelled,
                mbus.as_deref(),
            )
            .await
        }
        AGENT_TYPE_CLOUD => {
            run_external_agent(
                app,
                agent,
                task,
                session_id,
                task_cwd,
                &workspace_dir,
                exchange,
                ExternalBackend::Cloud,
                cancelled,
                mbus.as_deref(),
            )
            .await
        }
        _ => {
            run_sub_agent_inner(
                app,
                client,
                config,
                session_id,
                agent,
                task,
                workspace_dir,
                task_cwd,
                exchange,
                skill_access_root,
                &cancelled,
                mbus.as_deref(),
            )
            .await
        }
    };

    if let Some(bus) = &mbus {
        bus.finish_task(&result);
    }

    // Close the mission unless the sub-agent completed it explicitly: without
    // this, a stopped, failed or cancelled mission keeps reporting "running"
    // in the mission monitor forever.
    if result.status != "success" {
        close_mission(
            app,
            &mission_id,
            if result.status == "error" {
                "failed"
            } else {
                "stopped"
            },
        );
    }

    result
}

// ─── External agents (cli / cloud) ───────────────────────────────────────────

/// What a `cli` run needs beyond the agent settings: where it starts.
pub(crate) struct CliRunContext {
    cwd: PathBuf,
}

/// Upper bound for any external agent run's timeout.
pub(crate) const MAX_AGENT_TIMEOUT_SECS: u64 = 7_200;

/// Resolves a configured agent timeout: `0` disables it, while positive values
/// are capped at [`MAX_AGENT_TIMEOUT_SECS`].
pub(crate) fn resolve_agent_timeout(configured: u32) -> Option<Duration> {
    let seconds = (configured as u64).min(MAX_AGENT_TIMEOUT_SECS);
    (seconds > 0).then(|| Duration::from_secs(seconds))
}

/// Maps a finished run to the task/mission status. Only an exit-0 run is a
/// success: a user stop closes the mission as "stopped", while a non-zero exit
/// or a timeout is an "error" (it must not mark the mission accomplished).
pub(crate) fn task_status_for_run(run_status: &str) -> &'static str {
    match run_status {
        "success" => "success",
        "cancelled" => "stopped",
        _ => "error",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExternalBackend {
    Cli,
    Cloud,
}

impl ExternalBackend {
    fn label(self) -> &'static str {
        match self {
            ExternalBackend::Cli => "CLI",
            ExternalBackend::Cloud => "Cloud",
        }
    }
}

/// Runs a `cli` / `cloud` agent. The agent has no LLM loop of its own inside the
/// app: it receives one self-contained prompt, runs to completion (or the
/// timeout) and its output becomes the mission report.
pub(crate) async fn run_external_agent(
    app: &AppHandle,
    agent: &SubAgent,
    task: &Task,
    session_id: &str,
    task_cwd: PathBuf,
    workspace_dir: &Path,
    exchange: Option<&exchange::ExchangeArea>,
    backend: ExternalBackend,
    cancelled: Arc<AtomicBool>,
    mbus: Option<&mbus::MissionBus>,
) -> TaskResult {
    let mission_id = mission_id_for_task(task).to_string();
    crate::events::emit(
        &app,
        crate::events::AGENT_TASK_START,
        crate::events::AgentTaskStart {
            task_id: task.id.clone(),
            session_id: session_id.to_string(),
            agent_id: agent.id.clone(),
            agent_name: agent.name.clone(),
            description: task.description.clone(),
            cwd: task.cwd.clone(),
        },
    );

    {
        let state = app.state::<AppState>();
        let db = match state.db.lock() {
            Ok(db) => db,
            Err(err) => {
                let error = format!("Failed to lock database for mission initialization: {err}");
                crate::events::emit(
                    &app,
                    crate::events::AGENT_TASK_ERROR,
                    crate::events::AgentTaskError {
                        task_id: task.id.clone(),
                        session_id: session_id.to_string(),
                        agent_id: agent.id.clone(),
                        error: error.to_string(),
                    },
                );
                return TaskResult {
                    task_id: task.id.clone(),
                    agent_id: agent.id.clone(),
                    agent_name: agent.name.clone(),
                    status: "error".to_string(),
                    content: error,
                    tool_calls_count: 0,
                    tokens_used: 0,
                };
            }
        };

        if let Err(err) =
            initialize_mission_state(&db, session_id, agent, task, mbus.map(|bus| bus.bus_id()))
        {
            crate::events::emit(
                &app,
                crate::events::AGENT_TASK_ERROR,
                crate::events::AgentTaskError {
                    task_id: task.id.clone(),
                    session_id: session_id.to_string(),
                    agent_id: agent.id.clone(),
                    error: err.to_string(),
                },
            );
            return TaskResult {
                task_id: task.id.clone(),
                agent_id: agent.id.clone(),
                agent_name: agent.name.clone(),
                status: "error".to_string(),
                content: format!("Error: {}", err),
                tool_calls_count: 0,
                tokens_used: 0,
            };
        }
    }
    crate::events::emit(
        &app,
        crate::events::AGENT_TASK_STATE,
        json!({ "mission_id": mission_id, "session_id": session_id, "status": "running", "event": "initialized" }),
    );

    let mut prompt = build_external_prompt(
        agent,
        task,
        exchange,
        matches!(backend, ExternalBackend::Cli),
    );
    // External agents cannot call app tools, but a message queued before the
    // process starts can still be absorbed into its one-shot prompt.
    if let Some(bus) = mbus {
        let mut queued = bus.take_inbox(&task.id, mbus::MAX_DELIVERIES_PER_ROUND);
        // Close the race between reading the inbox and publishing `running`:
        // a sender that saw `pending` just before this point may have queued
        // one more message, so absorb it before the prompt is fixed.
        bus.mark_running(&task.id);
        queued.extend(bus.take_inbox(&task.id, mbus::MAX_DELIVERIES_PER_ROUND));
        if !queued.is_empty() {
            prompt.push_str("\n\nMISSION BUS MESSAGES (queued before you started):\n");
            for message in queued {
                prompt.push_str(&format!("- from {}: {}\n", message.from_name, message.body));
            }
        }
    }

    // CLI agents run in the task's working directory. Each run starts a
    // fresh CLI session; no session state is carried across agent calls.
    let cli_run = match backend {
        ExternalBackend::Cli => Some(CliRunContext {
            cwd: task_cwd.clone(),
        }),
        ExternalBackend::Cloud => None,
    };

    if agent.require_approval {
        if let Some(rejection) = request_external_agent_approval(
            app,
            session_id,
            agent,
            &prompt,
            backend,
            cli_run.as_ref(),
            Some(&cancelled),
        )
        .await
        {
            crate::events::emit(
                &app,
                crate::events::AGENT_TASK_ERROR,
                crate::events::AgentTaskError {
                    task_id: task.id.clone(),
                    session_id: session_id.to_string(),
                    agent_id: agent.id.clone(),
                    error: rejection.clone(),
                },
            );
            return TaskResult {
                task_id: task.id.clone(),
                agent_id: agent.id.clone(),
                agent_name: agent.name.clone(),
                status: "error".to_string(),
                content: rejection,
                tool_calls_count: 0,
                tokens_used: 0,
            };
        }
    }

    let outcome: Result<(&'static str, String, String), String> = match backend {
        ExternalBackend::Cli => {
            let cli_run = cli_run.as_ref().expect("CLI run context");
            cli::run(
                app,
                agent,
                &task.id,
                &prompt,
                cli_run.cwd.clone(),
                session_id,
                cancelled,
            )
            .await
            // The run status distinguishes "user stopped it" from a real
            // success so the mission is not marked accomplished on cancel.
            .map(|run| (run.status, run.output, run.summary))
            .map_err(|err| format!("CLI agent \"{}\" failed: {err}", agent.name))
        }
        ExternalBackend::Cloud => {
            // The runtime saves the media the endpoint returns (a base64
            // payload or a URL) into the task's deliverable directory and
            // reports the saved paths, so the main agent can read the files.
            let deliver = exchange.and_then(|area| area.deliver_target(&task.id));
            let params = sanitize_task_params(&task.params);
            cloud::run(
                app,
                agent,
                &task.id,
                &prompt,
                &task_cwd,
                session_id,
                workspace_dir,
                &task.images,
                &params,
                deliver.as_ref(),
                cancelled,
            )
            .await
            .map(|run| ("success", run.result, run.summary))
            .map_err(|err| format!("Cloud agent \"{}\" failed: {err}", agent.name))
        }
    };

    match outcome {
        Ok((run_status, content, summary)) => {
            let status = task_status_for_run(run_status);
            // A run the user stopped is not a success: the mission closes as
            // "stopped" (via run_sub_agent) instead of "accomplished". The same
            // holds for a non-zero exit or a timeout, which close it as
            // "failed" — only a real success records an accomplishment.
            if status == "success" {
                let state = app.state::<AppState>();
                let db = state.db.lock();
                if let Ok(db) = db {
                    let _ = mark_mission_accomplished(&db, &mission_id, Some(&content));
                }
            }
            // A failed/timeout run must show as an error in the agent panel and
            // the chat's tool-call group; the captured output still travels back
            // to the caller in `content`.
            if status == "error" {
                crate::events::emit(
                    &app,
                    crate::events::AGENT_TASK_ERROR,
                    crate::events::AgentTaskError {
                        task_id: task.id.clone(),
                        session_id: session_id.to_string(),
                        agent_id: agent.id.clone(),
                        error: summary.chars().take(200).collect::<String>(),
                    },
                );
            } else {
                crate::events::emit(
                    &app,
                    crate::events::AGENT_TASK_DONE,
                    crate::events::AgentTaskDone {
                        task_id: task.id.clone(),
                        session_id: session_id.to_string(),
                        agent_id: agent.id.clone(),
                        agent_name: agent.name.clone(),
                        summary: summary.chars().take(200).collect::<String>(),
                        // "success" | "stopped": the row must never show a
                        // completed checkmark for a run the user cancelled.
                        status: status.to_string(),
                    },
                );
            }
            TaskResult {
                task_id: task.id.clone(),
                agent_id: agent.id.clone(),
                agent_name: agent.name.clone(),
                status: status.to_string(),
                content,
                tool_calls_count: 0,
                tokens_used: 0,
            }
        }
        Err(err) => {
            // Cloud agents report a stop as an error message; surface the
            // mission as "stopped" rather than "failed" for those.
            let status = if err.contains("cancel") {
                "stopped"
            } else {
                "error"
            };
            crate::events::emit(
                &app,
                crate::events::AGENT_TASK_ERROR,
                crate::events::AgentTaskError {
                    task_id: task.id.clone(),
                    session_id: session_id.to_string(),
                    agent_id: agent.id.clone(),
                    error: err.to_string(),
                },
            );
            TaskResult {
                task_id: task.id.clone(),
                agent_id: agent.id.clone(),
                agent_name: agent.name.clone(),
                status: status.to_string(),
                content: format!("Error: {err}"),
                tool_calls_count: 0,
                tokens_used: 0,
            }
        }
    }
}

/// The single prompt handed to a `cli` / `cloud` agent: the task plus whatever
/// context the caller attached. External agents never see the chat history.
pub(crate) fn build_external_prompt(
    agent: &SubAgent,
    task: &Task,
    exchange: Option<&exchange::ExchangeArea>,
    local_files: bool,
) -> String {
    let mut prompt = String::new();
    if !agent.system_prompt.trim().is_empty() {
        prompt.push_str(agent.system_prompt.trim());
        prompt.push_str("\n\n");
    }
    prompt.push_str(task.description.trim());
    if !task.context.trim().is_empty() {
        prompt.push_str("\n\nContext:\n");
        prompt.push_str(task.context.trim());
    }
    if !task.images.is_empty() {
        if local_files {
            // A CLI agent can read the files itself at these paths.
            prompt.push_str("\n\nINPUT FILES (workspace-relative; read them with your tools):\n");
            for image in &task.images {
                prompt.push_str(&format!("- {image}\n"));
            }
        } else {
            // A cloud agent receives them inside the HTTP request body via
            // the template's image placeholders.
            prompt.push_str(&format!(
                "\n\nINPUT FILES: {} input image(s) are attached to the request body through the \
                 endpoint template's image placeholders — do not ask for their contents.\n",
                task.images.len()
            ));
        }
    }
    if let Some(area) = exchange {
        if local_files {
            prompt.push_str(&area.prompt_block(&task.id, true));
        } else {
            // The cloud agent cannot write the workspace itself, but the app
            // stores the media its endpoint returns (a base64 payload or a
            // URL) in the task's directory and reports the paths back.
            prompt.push_str(&format!(
                "\n\nDELIVERABLE EXCHANGE AREA (workspace-relative root: {}): the app saves any \
                 image / video / audio the endpoint returns (a base64 payload or a URL) into \
                 this task's directory there and reports the saved paths back to the caller. \
                 Answer with a short text description — never paste binary data or a long \
                 base64 payload into the answer.",
                area.relative_root()
            ));
        }
    }
    prompt
}

/// Trims a task-level `cwd` and drops the "workspace root" spellings the
/// planner may emit (`""`, `"."`, `"./"`, `".\\"`).
pub(crate) fn normalize_task_cwd(cwd: Option<&str>) -> Option<String> {
    let value = cwd?.trim();
    let value = value.trim_end_matches(['/', '\\']);
    if value.is_empty() || value == "." {
        return None;
    }
    Some(value.to_string())
}

/// Resolves the task's workspace-relative working directory. An unset `cwd`
/// means the workspace root; anything else is sandbox-checked with
/// `resolve_safe_path` and created when it does not exist yet (a task may
/// legitimately target a folder it is about to scaffold). This is the single
/// source of truth for where a sub-agent starts — the agent definition never
/// carries a directory of its own.
pub(crate) fn resolve_task_cwd(cwd: Option<&str>, workspace_dir: &Path) -> Result<PathBuf, String> {
    let Some(configured) = normalize_task_cwd(cwd) else {
        return Ok(workspace_dir.to_path_buf());
    };
    let path = crate::tools::resolve_safe_path(workspace_dir, &configured)?;
    if !path.is_dir() {
        std::fs::create_dir_all(&path).map_err(|err| {
            format!(
                "could not create the task's working directory '{}': {err}",
                path.display()
            )
        })?;
    }
    Ok(path)
}

/// Approval gate for `cli` / `cloud` agents: asked once per agent per app run
/// (unless `require_approval` is off, in which case the panel switch is the
/// standing authorization).
pub(crate) async fn request_external_agent_approval(
    app: &AppHandle,
    session_id: &str,
    agent: &SubAgent,
    prompt: &str,
    backend: ExternalBackend,
    cli_run: Option<&CliRunContext>,
    // The cancel flag of the turn / task that is waiting. Without it a Stop
    // leaves this wait holding the conversation's gate (and with it the turn's
    // concurrency slot) until the prompt's own ceiling, which is minutes.
    cancelled: Option<&Arc<AtomicBool>>,
) -> Option<String> {
    let state = app.state::<AppState>();
    if state
        .confirm.external_confirmed
        .lock()
        .map(|set| set.contains(&agent.id))
        .unwrap_or(false)
    {
        return None;
    }

    // The conversation's one gate: an agent approval queues behind that chat's
    // approval card or question form (the transcript shows one gate at a time),
    // and never behind the card of a chat the user is reading.
    let gate = state.confirm.gate(session_id).await;
    let _guard = gate.lock_owned().await;

    if state
        .confirm.external_confirmed
        .lock()
        .map(|set| set.contains(&agent.id))
        .unwrap_or(false)
    {
        return None;
    }

    let target = match backend {
        ExternalBackend::Cli => match cli_run {
            // The approval text must show the directory the agent will actually
            // start in.
            Some(cli_run) => cli::describe_run(agent, prompt, &cli_run.cwd)
                .map(|command| format!("It runs with your user permissions and can read and write files in the workspace.\n\n{}", command))
                .unwrap_or_else(|err| format!("Its command could not be resolved yet: {err}")),
            None => "Its working directory could not be resolved yet.".to_string(),
        },
        ExternalBackend::Cloud => format!(
            "It sends the task to a remote endpoint and can read and write files there.\n\nPOST {}",
            agent.cloud.endpoint.trim()
        ),
    };

    let confirm = crate::tools::request_tool_confirmation(
        app,
        // The card belongs to the conversation whose task is starting, so it
        // waits in that chat's slot and its gate — not wherever the user
        // happens to be.
        Some(session_id),
        format!(
            "The {} agent '{}' is about to run.\n\n{}",
            backend.label(),
            agent.name,
            target
        ),
        "external_agent".to_string(),
        target.clone(),
        "external_agent",
        "none",
        // An external agent carries no command risk report of its own.
        None,
        // Stop ends the wait instead of leaving the gate held for the ceiling.
        cancelled,
        None,
    )
    .await;

    if !confirm.confirmed {
        // Nobody answering and the user declining are two different events, and
        // the model must not be told the second when the first happened.
        if confirm.unanswered {
            return Some(format!(
                "Error: Nobody answered the confirmation to run the {} agent '{}' within {} minutes, so it did not start — {}",
                backend.label(),
                agent.name,
                crate::tools::GATE_TIMEOUT_SECS / 60,
                crate::tools::NO_ANSWER_GUIDANCE
            ));
        }
        return Some(format!(
            "Error: The user rejected running the {} agent '{}'. Do not retry it; ask the user how to proceed or do the work with the available tools.",
            backend.label(),
            agent.name
        ));
    }

    if let Ok(mut set) = state.confirm.external_confirmed.lock() {
        set.insert(agent.id.clone());
    }
    None
}

pub(crate) async fn run_sub_agent_inner(
    app: &AppHandle,
    client: &Client,
    config: &AppConfig,
    session_id: &str,
    agent: &SubAgent,
    task: &Task,
    workspace_dir: PathBuf,
    task_cwd: PathBuf,
    exchange: Option<&exchange::ExchangeArea>,
    skill_access_root: Option<PathBuf>,
    cancelled: &AtomicBool,
    mbus: Option<&mbus::MissionBus>,
) -> TaskResult {
    // Every task gets a private MCP process pool. The pool is shut down before
    // the task result leaves this function, so a finished/stopped/failed task
    // never leaves an MCP server behind. `Drop` covers unwind paths.
    let state = app.state::<AppState>();
    let mcp_session = mcp::AgentMcpSession::new();
    let result = run_llm_agent_body(
        app,
        client,
        config,
        session_id,
        agent,
        task,
        workspace_dir,
        task_cwd,
        exchange,
        skill_access_root,
        cancelled,
        &mcp_session,
        mbus,
    )
    .await;
    mcp_session.shutdown(&state).await;
    result
}
