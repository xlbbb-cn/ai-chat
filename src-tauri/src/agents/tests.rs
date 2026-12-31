//! Unit tests for `agents.rs`.

use super::*;

#[test]
fn provider_balance_errors_are_recognized() {
    for text in [
        "Upstream request failed: Insufficient account funds",
        "insufficient_quota",
        "Free usage limit reached",
        "This request requires more credits, or fewer max_tokens",
    ] {
        assert!(is_provider_balance_error(text), "{text}");
    }
    assert!(!is_provider_balance_error("Model is unavailable"));
    assert!(!is_provider_balance_error("connection reset by peer"));
}

/// The user's pre-typed config: an `llm` agent plus the legacy standalone
/// CLI-agent array. Loading it must yield two typed agents and drop the
/// legacy array.
#[test]
fn legacy_cli_agents_are_migrated_into_typed_agents() {
    let raw = r#"{
        "agents": [
            {
                "id": "code-writer",
                "name": "code-writer",
                "description": "reviews code",
                "system_prompt": "be precise",
                "allowed_tools": ["file_actions"],
                "max_iterations": 10,
                "enabled": true
            }
        ],
        "orchestration": { "use_agents": true, "auto_configure": false, "max_concurrent": 3, "mode": "parallel" },
        "cli_agents": [
            {
                "id": "opencode-agent",
                "name": "opencode",
                "description": "",
                "command": "C:\\Users\\x\\AppData\\Roaming\\npm\\opencode2.ps1",
                "args": ["run", "{prompt}"],
                "prompt_via": "arg",
                "model_args": [],
                "env": [],
                "default_timeout_seconds": 600,
                "enabled": true
            }
        ]
    }"#;

    let mut config: AgentsConfig = serde_json::from_str(raw).expect("legacy config parses");
    normalize_config(&mut config);

    assert_eq!(config.agents.len(), 2);
    assert!(config.cli_agents.is_empty());

    let llm_agent = config
        .agents
        .iter()
        .find(|agent| agent.id == "code-writer")
        .expect("llm agent kept");
    assert_eq!(llm_agent.agent_type, AGENT_TYPE_LLM);
    assert!(llm_agent.require_approval);

    let cli_agent = config
        .agents
        .iter()
        .find(|agent| agent.id == "opencode-agent")
        .expect("legacy CLI agent migrated");
    assert_eq!(cli_agent.agent_type, AGENT_TYPE_CLI);
    assert_eq!(
        cli_agent.cli.args,
        vec!["run".to_string(), "{prompt}".to_string()]
    );
    assert_eq!(cli_agent.cli.default_timeout_seconds, 600);
    assert!(cli_agent.cli.command.ends_with("opencode2.ps1"));

    // The legacy array must not come back when the config is serialized.
    let serialized = serde_json::to_string(&config).expect("serializes");
    assert!(!serialized.contains("\"cli_agents\""));
}

#[test]
fn failed_and_timed_out_runs_are_not_successes() {
    assert_eq!(task_status_for_run("success"), "success");
    assert_eq!(task_status_for_run("cancelled"), "stopped");
    // A non-zero exit or a timeout must not be reported as "success": the
    // mission would be marked accomplished and the panel would show a
    // green "done" badge for a failed run.
    assert_eq!(task_status_for_run("failed"), "error");
    assert_eq!(task_status_for_run("timeout"), "error");
}

#[test]
fn unknown_agent_types_fall_back_to_llm() {
    assert_eq!(normalize_agent_type("CLI"), AGENT_TYPE_CLI);
    assert_eq!(normalize_agent_type(" cloud "), AGENT_TYPE_CLOUD);
    assert_eq!(normalize_agent_type("banana"), AGENT_TYPE_LLM);
    assert_eq!(normalize_agent_type(""), AGENT_TYPE_LLM);
}

#[test]
fn zero_timeout_means_no_timeout() {
    // `0` disables the deadline for CLI and cloud agents.
    assert!(resolve_agent_timeout(0).is_none());
    assert_eq!(resolve_agent_timeout(600), Some(Duration::from_secs(600)));
    // Positive values stay capped at the documented maximum.
    assert_eq!(
        resolve_agent_timeout(u32::MAX),
        Some(Duration::from_secs(MAX_AGENT_TIMEOUT_SECS))
    );
}

#[test]
fn legacy_max_tokens_migrates_to_max_complete_tokens() {
    let mut config: AgentsConfig = serde_json::from_str(
        r#"{"agents":[
            {"id":"legacy","max_tokens":16384},
            {"id":"explicit","max_tokens":8192,"max_complete_tokens":2048},
            {"id":"zero","max_tokens":4096,"max_complete_tokens":0}
        ]}"#,
    )
    .expect("config parses");
    normalize_config(&mut config);

    // A legacy-only value is adopted and the dead field is cleared.
    assert_eq!(config.agents[0].max_complete_tokens, Some(16_384));
    assert_eq!(config.agents[0].max_tokens, None);
    // An explicit new value wins.
    assert_eq!(config.agents[1].max_complete_tokens, Some(2_048));
    assert_eq!(config.agents[1].max_tokens, None);
    // `0` is "unset", so the legacy value still applies.
    assert_eq!(config.agents[2].max_complete_tokens, Some(4_096));
    assert_eq!(config.agents[2].max_tokens, None);
}

#[test]
fn max_iterations_defaults_to_unlimited_and_is_capped() {
    let mut config: AgentsConfig = serde_json::from_str(
        r#"{"agents":[{"id":"default"},{"id":"huge","max_iterations":99999}]}"#,
    )
    .expect("config parses");
    normalize_config(&mut config);

    // Default changed from 10 to 0: the external task state ends a mission,
    // not an arbitrary round count.
    assert_eq!(config.agents[0].max_iterations, 0);
    // A hand-edited file cannot exceed the documented ceiling.
    assert_eq!(config.agents[1].max_iterations, MAX_AGENT_ITERATIONS);
}

#[test]
fn completion_limit_prefers_the_new_field() {
    let mut agent: SubAgent = serde_json::from_str(r#"{"id":"a"}"#).expect("agent parses");
    assert_eq!(
        resolve_completion_limit(&agent),
        LLM_DEFAULT_MAX_COMLETE_TOKENS
    );

    agent.max_tokens = Some(16_384);
    assert_eq!(resolve_completion_limit(&agent), 16_384);

    agent.max_complete_tokens = Some(2_048);
    assert_eq!(resolve_completion_limit(&agent), 2_048);

    // A zero in the current field means "unset", not "zero output".
    agent.max_complete_tokens = Some(0);
    assert_eq!(resolve_completion_limit(&agent), 16_384);
}

#[test]
fn v2_config_adopts_smart_selection_once() {
    // A v2 file always carried an explicit `false` (old default): adopt the
    // new default once …
    let mut config: AgentsConfig = serde_json::from_str(
        r#"{"version":2,"agents":[],"orchestration":{"use_agents":true,"auto_configure":false}}"#,
    )
    .expect("config parses");
    normalize_config(&mut config);
    assert!(config.orchestration.auto_configure);
    assert_eq!(config.version, 7);

    // … while a v3 file keeps whatever the user chose.
    let mut config: AgentsConfig = serde_json::from_str(
        r#"{"version":3,"agents":[],"orchestration":{"use_agents":true,"auto_configure":false}}"#,
    )
    .expect("config parses");
    normalize_config(&mut config);
    assert!(!config.orchestration.auto_configure);
}

#[test]
fn auto_plan_is_its_own_switch_and_defaults_on() {
    // A file written before the switch existed keeps planning on, so splitting
    // `use_agents` changed nothing for existing installs.
    let config: AgentsConfig = serde_json::from_str(
        r#"{"version":5,"agents":[],"orchestration":{"use_agents":true,"auto_configure":false}}"#,
    )
    .expect("config parses");
    assert!(config.orchestration.auto_plan);

    // Sub-agents available, planning off: the manual-delegation combination.
    let config: AgentsConfig = serde_json::from_str(
        r#"{"version":5,"agents":[],"orchestration":{"use_agents":true,"auto_plan":false,"auto_configure":false}}"#,
    )
    .expect("config parses");
    assert!(config.orchestration.use_agents);
    assert!(!config.orchestration.auto_plan);
    assert!(!config.orchestration.auto_configure);

    // Round trip keeps the three apart.
    let json = serde_json::to_string(&config.orchestration).expect("serializes");
    let back: AgentOrchestration = serde_json::from_str(&json).expect("parses back");
    assert!(back.use_agents);
    assert!(!back.auto_plan);
    assert!(!back.auto_configure);

    assert!(AgentOrchestration::default().auto_plan);
}

#[test]
fn orchestration_defaults_to_no_per_agent_cap() {
    // 0 = no per-agent cap: the same agent may run several instances at once,
    // so a sub-agent delegating one agent several times stays possible.
    assert_eq!(AgentOrchestration::default().max_per_agent, 0);
    // A file written before the field existed reads as 0 as well.
    let config: AgentsConfig = serde_json::from_str(
        r#"{"version":6,"agents":[],"orchestration":{"use_agents":true,"max_concurrent":3}}"#,
    )
    .expect("config parses");
    assert_eq!(config.orchestration.max_per_agent, 0);
}

#[test]
fn v3_config_migrates_the_old_iteration_default_once() {
    // The old panel always serialized `10`, so that is the old default, not
    // a deliberate cap. Any other value is the user's choice and survives.
    let mut config: AgentsConfig = serde_json::from_str(
        r#"{"version":3,"agents":[
            {"id":"old-default","max_iterations":10},
            {"id":"explicit","max_iterations":25}
        ]}"#,
    )
    .expect("config parses");
    normalize_config(&mut config);

    assert_eq!(config.agents[0].max_iterations, 0);
    assert_eq!(config.agents[1].max_iterations, 25);
    assert_eq!(config.version, 7);
}

#[test]
fn sub_agent_configs_drop_the_shared_memory_tool() {
    // v4 config: v5 adds `memory` once and v7 removes it again — a sub-agent
    // thread is isolated (PATCH v2.23) and holds no memory tool at all.
    let mut config: AgentsConfig = serde_json::from_str(
        r#"{"version":4,"agents":[
            {"id":"llm","agent_type":"llm","allowed_tools":["file_actions"]},
            {"id":"cli","agent_type":"cli","allowed_tools":[]}
        ]}"#,
    )
    .expect("config parses");
    normalize_config(&mut config);

    assert!(!config.agents[0]
        .allowed_tools
        .iter()
        .any(|tool| tool == "memory"));
    assert!(config.agents[0]
        .allowed_tools
        .iter()
        .any(|tool| tool == "file_actions"));
    assert!(!config.agents[1]
        .allowed_tools
        .iter()
        .any(|tool| tool == "memory"));
    assert_eq!(config.version, 7);

    // A v5 file that listed `memory` (v5 added it by default) loses it too.
    let mut config: AgentsConfig = serde_json::from_str(
        r#"{"version":5,"agents":[
            {"id":"llm","agent_type":"llm","allowed_tools":["file_actions","memory"]}
        ]}"#,
    )
    .expect("config parses");
    normalize_config(&mut config);
    assert!(!config.agents[0]
        .allowed_tools
        .iter()
        .any(|tool| tool == "memory"));
}

fn roster_ids(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|id| id.to_string()).collect()
}

#[test]
fn planner_model_defaults_to_the_main_model_and_wins_when_set() {
    let mut orchestration = AgentOrchestration::default();
    // Before the field existed every planner call ran on the main chat model.
    assert_eq!(orchestration.planner_model_or("gpt-main"), "gpt-main");

    orchestration.planner_model = Some("cheap-planner".to_string());
    assert_eq!(orchestration.planner_model_or("gpt-main"), "cheap-planner");
}

#[test]
fn planner_model_is_trimmed_and_blank_means_inherit() {
    let mut config: AgentsConfig = serde_json::from_str(
        r#"{"version":5,"orchestration":{"planner_model":"  cheap-planner  "}}"#,
    )
    .expect("config parses");
    normalize_config(&mut config);
    assert_eq!(
        config.orchestration.planner_model.as_deref(),
        Some("cheap-planner")
    );

    // Blank (a hand-edited file, or a form that sent "") inherits the main
    // model instead of pinning an empty id.
    let mut config: AgentsConfig =
        serde_json::from_str(r#"{"version":5,"orchestration":{"planner_model":"   "}}"#)
            .expect("config parses");
    normalize_config(&mut config);
    assert_eq!(config.orchestration.planner_model, None);
}

fn expect_mission(decision: PlanDecision) -> TaskPlan {
    match decision {
        PlanDecision::Mission(plan) => plan,
        PlanDecision::Direct { why } => {
            panic!("expected a mission plan, got a direct answer: {why}")
        }
    }
}

#[test]
fn plan_parser_strips_fences_and_preamble() {
    let raw = "Here is the plan you asked for:\n```json\n{\"tasks\":[{\"id\":\"t1\",\
               \"agent_id\":\"a\",\"description\":\"do it\",\"objective\":\"it is done when the file exists\",\
               \"preconditions\":\"none — starting from the conversation\"}],\
               \"execution_mode\":\"parallel\"}\n```\nEnjoy!";
    let (decision, issues) = parse_task_plan(raw, &roster_ids(&["a"])).expect("plan parses");
    let plan = expect_mission(decision);
    assert_eq!(plan.tasks.len(), 1);
    assert_eq!(plan.tasks[0].id, "t1");
    assert_eq!(plan.execution_mode, "parallel");
    assert!(issues.is_empty(), "unexpected issues: {issues:?}");
}

#[test]
fn plan_parser_trims_and_reports_missing_objective_and_preconditions() {
    // A task without an objective falls back to its description and reports the
    // gap; a task without preconditions reports it too — neither task is dropped.
    // Both fields are trimmed (a planner wraps them in newlines now and then).
    let raw = r#"{"tasks":[
        {"id":"t1","agent_id":"a","description":"do it"},
        {"id":"t2","agent_id":"a","description":"do more","objective":"  done when the file exists  ","preconditions":"  none — starting from the conversation  "}
    ],"execution_mode":"parallel"}"#;
    let (decision, issues) = parse_task_plan(raw, &roster_ids(&["a"])).expect("plan parses");
    let plan = expect_mission(decision);
    assert_eq!(plan.tasks.len(), 2);
    assert_eq!(plan.tasks[0].objective, "do it");
    assert_eq!(plan.tasks[1].objective, "done when the file exists");
    assert_eq!(
        plan.tasks[1].preconditions,
        "none — starting from the conversation"
    );
    assert!(issues
        .iter()
        .any(|issue| issue.contains("task 't1': empty objective, fell back to description")));
    assert!(issues
        .iter()
        .any(|issue| issue.contains("task 't1': empty preconditions")));
    assert!(!issues.iter().any(|issue| issue.contains("task 't2'")));
}

#[test]
fn plan_parser_repairs_near_json() {
    let raw = r#"{
        "tasks": [
            { "id": "t1", "agent_id": "a", "description": "one", }, // trailing comma
            { "id": "t2", "agent_id": "a", "description": "two" }
        ],
    }"#;
    let (decision, _) = parse_task_plan(raw, &roster_ids(&["a"])).expect("plan parses");
    let plan = expect_mission(decision);
    assert_eq!(plan.tasks.len(), 2);
}

#[test]
fn plan_parser_drops_unknown_agents_and_renames_duplicates() {
    let raw = r#"{"tasks":[
        {"id":"t1","agent_id":"a","description":"keep me"},
        {"id":"t1","agent_id":"a","description":"duplicate id"},
        {"id":"t2","agent_id":"ghost","description":"unknown agent"},
        {"id":"t3","agent_id":"a","description":"   "}
    ]}"#;
    let (decision, issues) = parse_task_plan(raw, &roster_ids(&["a"])).expect("plan parses");
    let plan = expect_mission(decision);
    // t2 (unknown agent) and t3 (empty description) are dropped; the
    // duplicate t1 is renamed so mission ids stay unique.
    assert_eq!(plan.tasks.len(), 2);
    assert_eq!(plan.tasks[0].id, "t1");
    assert_eq!(plan.tasks[1].id, "t1-2");
    assert!(issues.iter().any(|issue| issue.contains("ghost")));
    assert!(issues.iter().any(|issue| issue.contains("duplicate")));
}

#[test]
fn plan_parser_reserves_the_planner_id() {
    let raw = r#"{"tasks":[
        {"id":"planner","agent_id":"a","description":"model used the reserved id"},
        {"id":"t1","agent_id":"a","description":"normal"}
    ]}"#;
    let (decision, issues) = parse_task_plan(raw, &roster_ids(&["a"])).expect("plan parses");
    let plan = expect_mission(decision);
    assert_eq!(plan.tasks.len(), 2);
    assert_eq!(plan.tasks[0].id, "task");
    assert_eq!(plan.tasks[1].id, "t1");
    assert!(issues
        .iter()
        .any(|issue| issue.contains("reserved") || issue.contains("planner")));
}

#[test]
fn plan_parser_breaks_dependency_cycles() {
    let raw = r#"{"tasks":[
        {"id":"a1","agent_id":"a","description":"first","dependencies":["b1"]},
        {"id":"b1","agent_id":"a","description":"second","dependencies":["a1"]}
    ],"execution_mode":"parallel"}"#;
    let (decision, issues) = parse_task_plan(raw, &roster_ids(&["a"])).expect("plan parses");
    let plan = expect_mission(decision);
    assert_eq!(plan.tasks.len(), 2);
    // At least one edge is gone, so the scheduler can start somewhere.
    assert!(
        plan.tasks.iter().any(|task| task.dependencies.is_empty()),
        "cycle was not broken: {plan:?}"
    );
    assert!(issues.iter().any(|issue| issue.contains("cycle")));
}

#[test]
fn plan_parser_drops_dangling_dependencies() {
    let raw = r#"{"tasks":[
        {"id":"t1","agent_id":"a","description":"only task","dependencies":["missing","t1"]}
    ]}"#;
    let (decision, issues) = parse_task_plan(raw, &roster_ids(&["a"])).expect("plan parses");
    let plan = expect_mission(decision);
    assert!(plan.tasks[0].dependencies.is_empty());
    assert!(issues.iter().any(|issue| issue.contains("dependency")));
}

#[test]
fn plan_parser_keeps_and_normalizes_task_cwd() {
    let raw = r#"{"tasks":[
        {"id":"t1","agent_id":"a","description":"one","cwd":"  apps/web  "},
        {"id":"t2","agent_id":"a","description":"two","cwd":"./"},
        {"id":"t3","agent_id":"a","description":"three","cwd":null},
        {"id":"t4","agent_id":"a","description":"four"}
    ]}"#;
    let (decision, _) = parse_task_plan(raw, &roster_ids(&["a"])).expect("plan parses");
    let plan = expect_mission(decision);
    assert_eq!(plan.tasks[0].cwd.as_deref(), Some("apps/web"));
    assert_eq!(plan.tasks[1].cwd, None, "\"./\" means the workspace root");
    assert_eq!(plan.tasks[2].cwd, None, "null means the workspace root");
    assert_eq!(
        plan.tasks[3].cwd, None,
        "missing cwd means the workspace root"
    );
}

#[test]
fn resolve_task_cwd_is_sandboxed_and_creates_missing_directories() {
    let root = std::env::temp_dir().join(format!("rabbit-chat-studio-cwd-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&root).expect("temp workspace");

    // Unset / "." → the workspace root itself.
    assert_eq!(resolve_task_cwd(None, &root).unwrap(), root);
    assert_eq!(resolve_task_cwd(Some("."), &root).unwrap(), root);

    // An existing subdirectory is returned as-is.
    let existing = root.join("apps").join("web");
    std::fs::create_dir_all(&existing).expect("existing task dir");
    let resolved = resolve_task_cwd(Some("apps/web"), &root).expect("existing cwd");
    assert_eq!(
        resolved.canonicalize().unwrap(),
        existing.canonicalize().unwrap()
    );

    // A directory that does not exist yet is created (scaffolding tasks).
    let resolved = resolve_task_cwd(Some("./apps/new"), &root).expect("new cwd");
    assert!(resolved.is_dir(), "missing task dir was not created");
    assert!(resolved.ends_with("apps/new"));

    // Escapes and outside absolute paths are rejected.
    assert!(resolve_task_cwd(Some("../outside"), &root).is_err());
    let outside = std::env::temp_dir().display().to_string();
    assert!(resolve_task_cwd(Some(&outside), &root).is_err());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn plan_parser_rejects_unusable_plans() {
    // Not JSON at all.
    assert!(parse_task_plan("no plan here", &roster_ids(&["a"])).is_err());
    // Valid JSON, but every task is unusable.
    let raw = r#"{"tasks":[{"id":"t1","agent_id":"ghost","description":"x"}]}"#;
    let err = parse_task_plan(raw, &roster_ids(&["a"])).expect_err("no usable tasks");
    assert!(err.contains("ghost"), "unexpected error: {err}");
    // `delegate:true` without tasks is unusable.
    assert!(parse_task_plan(
        r#"{"delegate":true,"execution_mode":"parallel"}"#,
        &roster_ids(&["a"])
    )
    .is_err());
}

#[test]
fn plan_parser_honours_a_direct_answer() {
    let (decision, issues) = parse_task_plan(
        r#"{"delegate":false,"why":"simple question"}"#,
        &roster_ids(&["a"]),
    )
    .expect("decline parses");
    match decision {
        PlanDecision::Direct { why } => assert_eq!(why, "simple question"),
        PlanDecision::Mission(_) => panic!("expected a direct answer"),
    }
    assert!(issues.is_empty());

    // An explicit false wins even when the model also emitted tasks.
    let raw = r#"{"delegate":false,"why":"no","tasks":[
        {"id":"t1","agent_id":"a","description":"ignored"}
    ]}"#;
    let (decision, issues) = parse_task_plan(raw, &roster_ids(&["a"])).expect("decline parses");
    assert!(matches!(decision, PlanDecision::Direct { .. }));
    assert!(issues.iter().any(|issue| issue.contains("ignored")));
}

#[test]
fn json_extraction_handles_braces_inside_strings() {
    let raw =
        r#"prefix {"tasks":[{"id":"t1","agent_id":"a","description":"a } brace"}]} suffix"#;
    let extracted = extract_json_object(raw).expect("object found");
    assert!(extracted.starts_with('{'));
    assert!(extracted.ends_with('}'));
    assert!(extracted.contains("a } brace"));
}

#[test]
fn repaired_json_roundtrips_through_serde() {
    let raw = r#"{"tasks":[{"id":"t1","agent_id":"a","description":"x",}],}"#;
    let repaired = repair_json(raw);
    let _: Value = serde_json::from_str(&repaired).expect("repaired JSON parses");
}

#[test]
fn task_result_skipped_carries_reason() {
    let task = Task {
        id: "t1".to_string(),
        agent_id: "a".to_string(),
        description: "x".to_string(),
        objective: "x is done".to_string(),
        preconditions: String::new(),
        context: String::new(),
        cwd: None,
        images: Vec::new(),
        params: serde_json::Map::new(),
        dependencies: Vec::new(),
    };
    let result = TaskResult::skipped(&task, "agent a", "agent 'a' is not available");
    assert_eq!(result.status, "skipped");
    assert_eq!(result.task_id, "t1");
    assert!(result.content.contains("not available"));
}

#[test]
fn compact_list_caps_long_capability_lists() {
    let items: Vec<String> = (0..10).map(|i| format!("tool{i}")).collect();
    let text = compact_list(&items);
    assert!(text.ends_with(",…"), "unexpected list: {text}");
    assert!(text.len() < items.join(",").len());
    assert_eq!(compact_list(&[]), "-");
}

#[test]
fn conversation_summary_is_budgeted_and_keeps_the_newest_entries() {
    let records: Vec<crate::db::HistoryRecord> = (0..20)
        .map(|i| crate::db::HistoryRecord {
            id: i,
            session_id: "s".to_string(),
            role: if i % 2 == 0 {
                "user".to_string()
            } else {
                "assistant".to_string()
            },
            content: format!("message {i}"),
            timestamp: String::new(),
            tool_calls: None,
            reasoning_content: None,
            attachments: None,
            injections: None,
            error: None,
            status: None,
            usage_meta: None,
            reasoning_chars: None,
            reasoning_peek: None,
            tool_calls_digest: None,
            tool_calls_last: None,
            tool_calls_anchors: None,
        })
        .collect();

    let transcript = build_conversation_summary(&records);
    assert!(
        transcript.starts_with("[user]: message 8"),
        "got: {transcript}"
    );
    assert!(
        transcript.ends_with("[assistant]: message 19"),
        "got: {transcript}"
    );
    assert!(
        !transcript.contains("message 7"),
        "older entry was not dropped"
    );
}

#[test]
fn conversation_summary_respects_the_byte_budget() {
    let records: Vec<crate::db::HistoryRecord> = (0..20)
        .map(|i| crate::db::HistoryRecord {
            id: i,
            session_id: "s".to_string(),
            role: "user".to_string(),
            content: format!("{i}:{}", "x".repeat(5_000)),
            timestamp: String::new(),
            tool_calls: None,
            reasoning_content: None,
            attachments: None,
            injections: None,
            error: None,
            status: None,
            usage_meta: None,
            reasoning_chars: None,
            reasoning_peek: None,
            tool_calls_digest: None,
            tool_calls_last: None,
            tool_calls_anchors: None,
        })
        .collect();

    let transcript = build_conversation_summary(&records);
    let limit = CONVERSATION_SUMMARY_BUDGET_BYTES + CONVERSATION_SUMMARY_MESSAGE_BYTES + 20;
    assert!(
        transcript.len() <= limit,
        "transcript exceeded the budget: {} bytes",
        transcript.len()
    );
}

#[test]
fn mission_snapshot_clips_pathological_task_lists() {
    let tasks: Vec<MissionTaskRecord> = (0..SNAPSHOT_MAX_TASKS + 5)
        .map(|i| MissionTaskRecord {
            task_id: format!("t{i}"),
            name: format!("task {i}"),
            description: "x".repeat(2_000),
            status: "pending".to_string(),
        })
        .collect();
    let snapshot = build_active_tasks_snapshot(&tasks);
    assert!(snapshot.contains("more task(s)"));
    for line in snapshot.lines() {
        assert!(
            line.chars().count() <= SNAPSHOT_TASK_DESC_MAX_CHARS + 10,
            "line not clipped: {} chars",
            line.chars().count()
        );
    }

    let mission = MissionStateSnapshot {
        mission_id: "m1".to_string(),
        root_task_description: "root".to_string(),
        root_task_objective: "root objective".to_string(),
        root_task_preconditions: String::new(),
        root_task_context: "c".repeat(10_000),
        mission_accomplished: false,
        final_report: String::new(),
        active_tasks: Vec::new(),
    };
    let prompt = build_mission_snapshot_prompt(&mission);
    assert!(
        prompt.chars().count() < SNAPSHOT_CONTEXT_MAX_CHARS + 400,
        "snapshot not clipped: {} chars",
        prompt.chars().count()
    );
}

#[test]
fn mission_snapshot_states_the_objective_and_preconditions() {
    let mission = MissionStateSnapshot {
        mission_id: "m1".to_string(),
        root_task_description: "review the patch".to_string(),
        root_task_objective: "the review is written and names the three risks".to_string(),
        root_task_preconditions: "t1/report.md exists; the suite passes".to_string(),
        root_task_context: "ctx".to_string(),
        mission_accomplished: false,
        final_report: String::new(),
        active_tasks: Vec::new(),
    };
    let prompt = build_mission_snapshot_prompt(&mission);
    assert!(
        prompt.contains("Objective (authoritative): the review is written and names the three risks")
    );
    assert!(prompt.contains("Preconditions: t1/report.md exists; the suite passes"));
}

#[test]
fn mission_state_roundtrips_objective_and_preconditions() {
    let db = crate::db::open_memory_db().expect("memory db");
    let agent = llm_agent("a", "Agent A");
    let task = Task {
        id: "t7".to_string(),
        agent_id: "a".to_string(),
        description: "review the patch".to_string(),
        objective: "the review is written and names the three risks".to_string(),
        preconditions: "t1/report.md exists; the suite passes".to_string(),
        context: "ctx".to_string(),
        cwd: None,
        images: Vec::new(),
        params: serde_json::Map::new(),
        dependencies: Vec::new(),
    };
    initialize_mission_state(&db, "s1", &agent, &task, None).expect("mission init");
    let snapshot = load_mission_state(&db, "t7").expect("mission loads");
    assert_eq!(snapshot.root_task_description, "review the patch");
    assert_eq!(
        snapshot.root_task_objective,
        "the review is written and names the three risks"
    );
    assert_eq!(
        snapshot.root_task_preconditions,
        "t1/report.md exists; the suite passes"
    );
}

// ─── P2: the per-agent thread (PATCH v2.23) ──────────────────────────────────

#[test]
fn agent_thread_roundtrips_messages_and_the_summary_watermark() {
    let db = crate::db::open_memory_db().expect("memory db");
    let agent = llm_agent("reviewer", "Reviewer");
    super::thread::ensure_thread(&db, &agent).expect("thread row");

    let brief = json!({ "role": "user", "content": "Execute this mission.\nPrimary task: review" });
    let brief_id = super::thread::append_thread_message(
        &db,
        &agent.id,
        "user",
        "task",
        &brief,
        Some(&json!({ "task_id": "t1", "session_id": "s1" })),
    )
    .expect("append brief");
    let run_id = super::thread::append_thread_message(
        &db,
        &agent.id,
        "assistant",
        "run",
        &json!({ "role": "assistant", "content": null, "tool_calls": [{
            "id": "call_1", "type": "function",
            "function": { "name": "file_actions", "arguments": "{}" }
        }] }),
        None,
    )
    .expect("append run");

    // Before any summary the window is the whole thread, oldest first, and the
    // message object round-trips verbatim (tool_calls included).
    let window = super::thread::load_thread_window(&db, &agent.id, 0).expect("window");
    assert_eq!(window.len(), 2);
    assert_eq!(window[0].id, brief_id);
    assert_eq!(window[0].kind, "task");
    assert_eq!(window[1].id, run_id);
    assert!(window[1].message["tool_calls"].is_array());

    // The watermark is an id, not a count: folding everything up to `brief_id`
    // leaves only the messages after it.
    super::thread::save_thread_summary(&db, &agent.id, "1. Completed Work\n…", brief_id, "anchor")
        .expect("summary");
    let summary = super::thread::load_thread_summary(&db, &agent.id)
        .expect("load summary")
        .expect("summary row");
    assert_eq!(summary.covered_until_id, brief_id);
    assert_eq!(summary.boundary_text, "anchor");
    let after = super::thread::load_thread_window(&db, &agent.id, summary.covered_until_id)
        .expect("window after watermark");
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].id, run_id);

    // The UI view hands the summary, the newest messages and the total.
    let view = super::thread::load_thread_view(&db, &agent.id, 10).expect("view");
    assert_eq!(view.agent_name, "Reviewer");
    assert_eq!(view.total, 2);
    assert_eq!(view.messages.len(), 2);
    assert_eq!(
        view.summary.as_ref().map(|row| row.covered_until_id),
        Some(brief_id)
    );
}

#[test]
fn thread_request_puts_the_summary_ahead_of_the_window_and_the_snapshot_last() {
    let summary = super::thread::ThreadSummary {
        summary: "1. Completed Work\n- reviewed the patch".to_string(),
        covered_until_id: 7,
        boundary_text: String::new(),
        updated_at: String::new(),
    };
    let window = vec![json!({ "role": "user", "content": "follow-up task" })];
    let messages = super::thread::build_thread_agent_messages(
        "STATIC SYSTEM",
        Some(&summary),
        &window,
        "MISSION SNAPSHOT",
    );
    assert_eq!(messages.len(), 4);
    assert_eq!(messages[0]["role"], "system");
    assert_eq!(messages[0]["content"], "STATIC SYSTEM");
    // The summary is a user-role message with the chat's summary marker and
    // continuation framing — and no verify note pointing at tools a sub-agent
    // does not have (`history_recall`, the session memory archive).
    assert_eq!(messages[1]["role"], "user");
    let summary_text = messages[1]["content"].as_str().expect("summary text");
    assert!(summary_text.starts_with("INTERNAL CONTEXT - SESSION SUMMARY"));
    assert!(summary_text.contains("This session is being continued"));
    assert!(summary_text.contains("reviewed the patch"));
    assert!(!summary_text.contains("history_recall"));
    // No summary row: the window starts right after the system prompt.
    let without_summary = super::thread::build_thread_agent_messages(
        "STATIC SYSTEM",
        None,
        &window,
        "MISSION SNAPSHOT",
    );
    assert_eq!(without_summary.len(), 3);
    assert_eq!(without_summary[1]["content"], "follow-up task");
    assert_eq!(without_summary.last().unwrap()["content"], "MISSION SNAPSHOT");
    assert_eq!(messages.last().unwrap()["content"], "MISSION SNAPSHOT");
}

#[test]
fn a_sub_agent_holds_no_memory_skill_or_evolution_tool_or_prompt() {
    let mut agent = llm_agent("reviewer", "Reviewer");
    // An old config still lists `memory` and the evolved tool ids.
    agent.allowed_tools = vec![
        "file_actions".to_string(),
        "memory".to_string(),
        "use_skill".to_string(),
        "mcp_self".to_string(),
        "agent_admin".to_string(),
        "timer".to_string(),
        "run_shell".to_string(),
    ];
    assert_eq!(
        sub_agent_tool_ids(&agent),
        vec!["file_actions".to_string(), "run_shell".to_string()]
    );

    // The static prompt carries the agent's own prompt and the execution
    // rules — no self-evolution / shared-memory / skills block.
    agent.system_prompt = "You review patches.".to_string();
    let prompt = build_agent_static_system_prompt(&agent, "");
    assert!(prompt.contains("You review patches."));
    assert!(!prompt.contains("SHARED MEMORY"));
    assert!(!prompt.contains("SELF-EVOLUTION"));
    assert!(!prompt.contains("skills"));
    assert!(!prompt.contains("memory"));
}

fn temp_agents_dir(label: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("rabbit-chat-studio-agents-{label}-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn llm_agent(id: &str, name: &str) -> SubAgent {
    SubAgent {
        id: id.to_string(),
        name: name.to_string(),
        description: String::new(),
        agent_type: AGENT_TYPE_LLM.to_string(),
        system_prompt: String::new(),
        model: None,
        max_complete_tokens: None,
        max_tokens: None,
        temperature: None,
        allowed_tools: Vec::new(),
        allowed_skills: Vec::new(),
        max_iterations: 10,
        enable_mcp: false,
        emoji: None,
        color: None,
        file: None,
        parse_error: None,
        configured: true,
        cli: Default::default(),
        cloud: Default::default(),
        require_approval: true,
        enabled: false,
    }
}

#[test]
fn saving_config_keeps_only_runtime_config_for_file_backed_agents() {
    let dir = temp_agents_dir("save");
    let path = dir.join("sub_agents.json");

    let mut virtual_agent = llm_agent("engineering/virtual", "Virtual");
    virtual_agent.file = Some("engineering/virtual.md".to_string());
    virtual_agent.configured = false;

    let mut configured = llm_agent("custom/configured", "Configured");
    configured.file = Some("custom/configured.md".to_string());
    configured.system_prompt = "be precise".to_string();
    configured.description = "reviews code".to_string();
    configured.emoji = Some("🤖".to_string());
    configured.enable_mcp = true;

    let mut cli: SubAgent =
        serde_json::from_str(r#"{"id":"cli","name":"OpenCode","description":"","agent_type":"cli","cli":{"command":"opencode"}}"#)
            .expect("cli agent parses");
    cli.configured = true;

    let config = AgentsConfig {
        version: 99,
        agents: vec![virtual_agent, configured, cli],
        orchestration: AgentOrchestration::default(),
        cli_agents: Vec::new(),
    };
    save_agents_config_file(&path, &config).expect("save");

    let saved: Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("read config"))
            .expect("json");
    assert_eq!(saved["version"], 7);
    let agents = saved["agents"].as_array().expect("agents array");
    assert_eq!(agents.len(), 2, "virtual agents are never persisted");

    let llm = agents
        .iter()
        .find(|agent| agent["id"] == "custom/configured")
        .expect("configured llm agent");
    assert!(llm.get("name").is_none());
    assert!(llm.get("description").is_none());
    assert!(llm.get("system_prompt").is_none());
    assert!(llm.get("emoji").is_none());
    assert!(llm.get("cli").is_none());
    assert!(llm.get("cloud").is_none());
    assert!(llm.get("require_approval").is_none());
    assert_eq!(llm["file"], "custom/configured.md");
    assert_eq!(llm["enable_mcp"], true);
    assert!(llm.get("configured").is_none());

    let cli = agents
        .iter()
        .find(|agent| agent["id"] == "cli")
        .expect("cli agent");
    assert_eq!(cli["name"], "OpenCode");
    assert!(cli.get("enable_mcp").is_none());

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn indexed_agents_serialize_with_the_fields_the_panel_reads() {
    let dir = temp_agents_dir("serialize");
    let path = dir.join("sub_agents.json");
    let root = dir.join("agents");
    std::fs::write(&path, r#"{ "agents": [] }"#).expect("write config");
    std::fs::create_dir_all(root.join("custom")).expect("agents dir");
    std::fs::write(
        root.join("custom/reviewer.md"),
        "---\nname: Reviewer\ndescription: reviews code\nemoji: 👀\n---\n\nbe precise\n",
    )
    .expect("write agent");
    // The panel lists discovered agents from the manifest, not a scan.
    super::files::write_index(&root, &super::files::build_index(&root)).expect("write index");

    let resolved = load_sub_agent_list(&path);
    let value = serde_json::to_value(
        resolved
            .iter()
            .find(|agent| agent.file.as_deref() == Some("custom/reviewer.md"))
            .expect("indexed agent"),
    )
    .expect("serialize");

    // The panel's draft conversion reads `cli`/`cloud` for every type and
    // the enable checkbox reads `require_approval`, so these must stay in
    // the API payload even though the config file omits them.
    assert_eq!(value["name"], "Reviewer");
    assert_eq!(value["description"], "reviews code");
    assert_eq!(value["emoji"], "👀");
    assert!(value["cli"].is_object());
    assert!(value["cloud"].is_object());
    assert_eq!(value["require_approval"], true);
    assert_eq!(value["allowed_skills"], serde_json::json!([]));

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn configured_load_migrates_inline_prompts_and_panel_reads_the_index() {
    let dir = temp_agents_dir("resolved");
    let path = dir.join("sub_agents.json");
    let root = dir.join("agents");
    std::fs::write(
        &path,
        r#"{
            "agents": [{
                "id": "legacy",
                "name": "Legacy",
                "description": "old",
                "system_prompt": "be precise",
                "enabled": true
            }],
            "orchestration": { "use_agents": false }
        }"#,
    )
    .expect("write config");

    std::fs::create_dir_all(root.join("engineering")).expect("agents dir");
    std::fs::write(
        root.join("engineering/library.md"),
        "---\nname: Library\ndescription: from disk\nemoji: 📚\n---\n\nlibrary prompt\n",
    )
    .expect("write library agent");

    // Runtime resolution sees configured agents only; the library file must
    // not be discovered until Refresh writes the manifest.
    let configured = load_configured_agents(&path);
    assert_eq!(configured.agents.len(), 1);
    let legacy = configured
        .agents
        .iter()
        .find(|agent| agent.id == "legacy")
        .expect("legacy agent");
    assert_eq!(legacy.file.as_deref(), Some("custom/legacy.md"));
    assert!(legacy.system_prompt.is_empty());
    assert!(root.join("custom/legacy.md").is_file());

    // Refresh (index build + replace) makes the file visible to the panel.
    super::files::write_index(&root, &super::files::build_index(&root)).expect("write index");
    let resolved = load_sub_agent_list(&path);
    let library = resolved
        .iter()
        .find(|agent| agent.file.as_deref() == Some("engineering/library.md"))
        .expect("indexed library agent");
    assert!(!library.configured);
    assert!(!library.enabled);
    assert_eq!(library.name, "Library");
    assert_eq!(library.emoji.as_deref(), Some("📚"));
    assert_eq!(
        library.allowed_tools,
        vec!["file_actions".to_string()]
    );
    assert!(!library.enable_mcp);

    let saved: Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("read config"))
            .expect("json");
    let agents = saved["agents"].as_array().expect("agents array");
    assert_eq!(
        agents.len(),
        1,
        "only the migrated config entry is persisted"
    );
    assert_eq!(agents[0]["id"], "legacy");
    assert_eq!(agents[0]["file"], "custom/legacy.md");
    assert!(agents[0].get("system_prompt").is_none());

    std::fs::remove_dir_all(&dir).ok();
}

// ─── Deterministic judgement ─────────────────────────────────────────────────
// Each of these replaced a prompt rule with code: the model no longer decides
// concurrency, cwd safety or whether a request is worth a mission.

fn plan_task(id: &str, dependencies: &[&str]) -> Task {
    Task {
        id: id.to_string(),
        agent_id: "a".to_string(),
        description: "x".to_string(),
        objective: String::new(),
        preconditions: String::new(),
        context: String::new(),
        cwd: None,
        images: Vec::new(),
        params: serde_json::Map::new(),
        dependencies: dependencies.iter().map(|dep| dep.to_string()).collect(),
    }
}

fn user_message(text: &str) -> crate::llm_client::ChatMessage {
    crate::llm_client::ChatMessage {
        role: "user".to_string(),
        content: serde_json::json!(text),
        reasoning_content: None,
        loaded_skills: None,
    }
}

#[test]
fn execution_mode_follows_the_dependency_graph() {
    // No dependencies at all: everything may start together.
    assert_eq!(
        derive_execution_mode(&[plan_task("t1", &[]), plan_task("t2", &[])]),
        "parallel"
    );
    // A chain: every wave holds one task, so it can only run one at a time.
    assert_eq!(
        derive_execution_mode(&[
            plan_task("t1", &[]),
            plan_task("t2", &["t1"]),
            plan_task("t3", &["t2"]),
        ]),
        "sequential"
    );
    // A diamond still has a wide wave, so it stays parallel.
    assert_eq!(
        derive_execution_mode(&[
            plan_task("a", &[]),
            plan_task("b", &["a"]),
            plan_task("c", &["a"]),
            plan_task("d", &["b", "c"]),
        ]),
        "parallel"
    );
    assert_eq!(derive_execution_mode(&[plan_task("solo", &[])]), "parallel");
}

fn ready_ids(tasks: &[Task]) -> Vec<&str> {
    tasks.iter().map(|task| task.id.as_str()).collect()
}

#[test]
fn critical_path_priority_orders_a_diamond() {
    // a → {b, c} → d: `a` heads the longest chain, so it outranks the middle
    // tasks, and the sink `d` is last. `b` and `c` tie and keep plan order.
    let tasks = vec![
        plan_task("a", &[]),
        plan_task("b", &["a"]),
        plan_task("c", &["a"]),
        plan_task("d", &["b", "c"]),
    ];
    let priorities = task_priorities(&tasks);
    assert_eq!(priorities["a"], 3);
    assert_eq!(priorities["b"], 2);
    assert_eq!(priorities["c"], 2);
    assert_eq!(priorities["d"], 1);

    let mut schedule = DagSchedule::new(tasks, 0);
    let first = schedule.take_ready(1);
    assert_eq!(ready_ids(&first), vec!["a"]);
    schedule.settle("a");
    let middle = schedule.take_ready(2);
    assert_eq!(ready_ids(&middle), vec!["b", "c"]);
    schedule.settle("b");
    let after_b = schedule.take_ready(2);
    assert!(after_b.is_empty(), "d still waits for c");
    schedule.settle("c");
    let last = schedule.take_ready(2);
    assert_eq!(ready_ids(&last), vec!["d"]);
}

#[test]
fn ready_order_breaks_ties_by_plan_order() {
    // No dependencies: every task ranks 1, so plan order decides.
    let mut schedule = DagSchedule::new(
        vec![
            plan_task("t1", &[]),
            plan_task("t2", &[]),
            plan_task("t3", &[]),
        ],
        0,
    );
    let first = schedule.take_ready(1);
    assert_eq!(ready_ids(&first), vec!["t1"]);

    // Equal upward rank (both chain heads) breaks by plan order; once one
    // chain head settles, its successor (rank 1) yields to the other head
    // (rank 2) even though the successor sits earlier in the plan.
    let mut schedule = DagSchedule::new(
        vec![
            plan_task("x", &[]),
            plan_task("y", &["x"]),
            plan_task("a", &[]),
            plan_task("b", &["a"]),
        ],
        0,
    );
    let first = schedule.take_ready(1);
    assert_eq!(ready_ids(&first), vec!["x"], "ties keep plan order");
    schedule.settle("x");
    let next = schedule.take_ready(1);
    assert_eq!(ready_ids(&next), vec!["a"], "higher rank beats plan order");
}

#[test]
fn completed_task_releases_its_slot_without_a_wave_barrier() {
    // limit = 2: `slow` and `fast1` take the slots. When `fast1` settles its
    // slot must go to `fast2` at once — the old wave batch waited for the
    // slowest task of the batch before releasing anything.
    let mut schedule = DagSchedule::new(
        vec![
            plan_task("slow", &[]),
            plan_task("fast1", &[]),
            plan_task("fast2", &[]),
        ],
        0,
    );
    let first = schedule.take_ready(2);
    assert_eq!(ready_ids(&first), vec!["slow", "fast1"]);
    schedule.settle("fast1");
    let next = schedule.take_ready(1);
    assert_eq!(
        ready_ids(&next),
        vec!["fast2"],
        "the freed slot is reused immediately while `slow` still runs"
    );
    let none = schedule.take_ready(1);
    assert!(none.is_empty());

    // A dependent also starts on the completion that settles its dependency,
    // not after a whole wave finishes.
    let mut schedule = DagSchedule::new(
        vec![
            plan_task("dep", &[]),
            plan_task("child", &["dep"]),
            plan_task("other", &[]),
        ],
        0,
    );
    let first = schedule.take_ready(2);
    assert_eq!(ready_ids(&first), vec!["dep", "other"]);
    schedule.settle("dep");
    let next = schedule.take_ready(1);
    assert_eq!(ready_ids(&next), vec!["child"]);
}

#[test]
fn a_blocked_dependency_cascades_through_the_chain() {
    let mut schedule = DagSchedule::new(
        vec![
            plan_task("a", &[]),
            plan_task("b", &["a"]),
            plan_task("c", &["b"]),
            plan_task("d", &[]),
        ],
        0,
    );
    let first = schedule.take_ready(1);
    assert_eq!(ready_ids(&first), vec!["a"]);
    schedule.block("a"); // e.g. the task was skipped before it could run
    let skipped = schedule.take_cascade_skips();
    let ids: Vec<&str> = skipped.iter().map(|(task, _)| task.id.as_str()).collect();
    assert_eq!(ids, vec!["b", "c"], "the chain cascades to a fixpoint");
    assert_eq!(skipped[0].1, vec!["a".to_string()]);
    assert_eq!(skipped[1].1, vec!["b".to_string()]);
    let next = schedule.take_ready(2);
    assert_eq!(ready_ids(&next), vec!["d"], "the unrelated task still runs");
}

#[test]
fn no_per_agent_cap_runs_multiple_instances_of_one_agent() {
    // Default (0): one agent may run several instances at once — a
    // sub-agent's parallel calls to the same agent stay allowed; only the
    // global slots bound them.
    let mut tasks = vec![
        plan_task("same-1", &[]),
        plan_task("same-2", &[]),
        plan_task("other", &[]),
    ];
    tasks[2].agent_id = "b".to_string();
    let mut schedule = DagSchedule::new(tasks, 0);
    let started = schedule.take_ready(3);
    assert_eq!(ready_ids(&started), vec!["same-1", "same-2", "other"]);
}

#[test]
fn per_agent_cap_defers_a_second_instance_but_runs_other_agents() {
    // Cap 1: x's second instance waits while x1 runs, but y's task still
    // takes its slot — the cap never leaves a slot idle for other agents.
    let mut tasks = vec![
        plan_task("x1", &[]),
        plan_task("x2", &[]),
        plan_task("x3", &[]),
        plan_task("y1", &[]),
    ];
    tasks[3].agent_id = "y".to_string();
    let mut schedule = DagSchedule::new(tasks, 1);

    let started = schedule.take_ready(4);
    assert_eq!(ready_ids(&started), vec!["x1", "y1"]);
    let held = schedule.take_ready(1);
    assert!(held.is_empty(), "x2 and x3 wait while x1 runs");

    // A failed (blocked) instance releases x's place as well, so the cap
    // cannot leak; then x2 settles and x3 takes the released place.
    schedule.block("x1");
    let next = schedule.take_ready(2);
    assert_eq!(ready_ids(&next), vec!["x2"]);
    schedule.settle("x2");
    let last = schedule.take_ready(2);
    assert_eq!(ready_ids(&last), vec!["x3"]);

    // Cap 2 lets two instances of one agent run together; the third waits.
    let mut schedule = DagSchedule::new(
        vec![
            plan_task("m1", &[]),
            plan_task("m2", &[]),
            plan_task("m3", &[]),
        ],
        2,
    );
    let started = schedule.take_ready(3);
    assert_eq!(ready_ids(&started), vec!["m1", "m2"]);
    let held = schedule.take_ready(1);
    assert!(held.is_empty());
}

#[test]
fn added_task_waits_for_its_dependencies_and_then_runs() {
    let mut schedule = DagSchedule::new(vec![plan_task("a", &[])], 0);
    schedule
        .add_task(plan_task("b", &["a"]))
        .expect("a task depending on a known one is valid");
    let first = schedule.take_ready(2);
    assert_eq!(ready_ids(&first), vec!["a"]);
    schedule.settle("a");
    let next = schedule.take_ready(2);
    assert_eq!(ready_ids(&next), vec!["b"]);
}

#[test]
fn added_task_can_depend_on_an_already_settled_task() {
    let mut schedule = DagSchedule::new(vec![plan_task("a", &[])], 0);
    let first = schedule.take_ready(1);
    assert_eq!(ready_ids(&first), vec!["a"]);
    schedule.settle("a");
    schedule
        .add_task(plan_task("b", &["a"]))
        .expect("dependency already fulfilled");
    let next = schedule.take_ready(1);
    assert_eq!(ready_ids(&next), vec!["b"]);
}

#[test]
fn adding_a_dependent_raises_its_ancestors_priority() {
    // `a` and `x` are both free and `a` is first in plan order. Adding `b`
    // depending on `x` turns `x` into a chain head (upward rank 2), so it now
    // outranks `a` in the next fill.
    let mut schedule = DagSchedule::new(vec![plan_task("a", &[]), plan_task("x", &[])], 0);
    schedule.add_task(plan_task("b", &["x"])).expect("valid");
    let order = schedule.take_ready(2);
    assert_eq!(ready_ids(&order), vec!["x", "a"]);
}

#[test]
fn added_task_is_rejected_for_duplicate_ids_and_the_task_cap() {
    let mut schedule = DagSchedule::new(vec![plan_task("a", &[])], 0);
    let (task, reason) = schedule
        .add_task(plan_task("a", &[]))
        .expect_err("duplicate id is refused");
    assert_eq!(task.id, "a");
    assert!(reason.contains("already used"), "message was: {reason}");

    let mut schedule = DagSchedule::new(Vec::new(), 0);
    for index in 0..MAX_PLAN_TASKS {
        schedule
            .add_task(plan_task(&format!("t{index}"), &[]))
            .expect("within the task cap");
    }
    let (_task, reason) = schedule
        .add_task(plan_task("overflow", &[]))
        .expect_err("over the cap is refused");
    assert!(reason.contains("max"), "message was: {reason}");
}

#[test]
fn cancelling_a_pending_task_blocks_it_and_cascades_to_dependents() {
    let mut schedule = DagSchedule::new(
        vec![
            plan_task("a", &[]),
            plan_task("b", &["a"]),
            plan_task("c", &[]),
        ],
        0,
    );
    let cancelled = schedule.cancel_pending("a").expect("a had not started");
    assert_eq!(cancelled.id, "a");
    assert!(schedule.cancel_pending("a").is_none(), "already cancelled");
    let skipped = schedule.take_cascade_skips();
    let ids: Vec<&str> = skipped.iter().map(|(task, _)| task.id.as_str()).collect();
    assert_eq!(ids, vec!["b"]);
    assert_eq!(skipped[0].1, vec!["a".to_string()]);
}

#[test]
fn cancelling_a_task_that_already_started_is_refused() {
    let mut schedule = DagSchedule::new(vec![plan_task("a", &[]), plan_task("b", &[])], 0);
    let started = schedule.take_ready(1);
    assert_eq!(ready_ids(&started), vec!["a"]);
    assert!(schedule.cancel_pending("a").is_none(), "a is running");
    assert_eq!(
        schedule.cancel_pending("b").map(|task| task.id),
        Some("b".to_string())
    );
}

#[test]
fn an_escaping_cwd_is_cleared_at_parse_time() {
    let raw = r#"{"tasks":[
        {"id":"t1","agent_id":"a","description":"one","cwd":"../outside"},
        {"id":"t2","agent_id":"a","description":"two","cwd":"/etc/passwd"},
        {"id":"t3","agent_id":"a","description":"three","cwd":"apps/web"}
    ]}"#;
    let (decision, issues) = parse_task_plan(raw, &roster_ids(&["a"])).expect("plan parses");
    let plan = expect_mission(decision);
    assert_eq!(plan.tasks[0].cwd, None, "'../outside' must not survive");
    assert_eq!(plan.tasks[1].cwd, None, "an absolute path must not survive");
    assert_eq!(plan.tasks[2].cwd.as_deref(), Some("apps/web"));
    assert_eq!(
        issues.iter().filter(|issue| issue.contains("cwd")).count(),
        2,
        "both cleared paths are reported: {issues:?}"
    );
}

#[test]
fn delegation_hint_settles_only_the_clear_cases() {
    let hint = |text: &str| delegation_hint(&[user_message(text)]);
    // Short, single line, nothing to fetch or build.
    assert_eq!(hint("解释一下什么是幂等"), DelegationHint::No);
    // Anything with a path, a link or a fence stays with the model.
    assert_eq!(hint("看下 src/app.tsx"), DelegationHint::Unsure);
    assert_eq!(hint("打开 https://example.com"), DelegationHint::Unsure);
    // Two links or two code blocks are plainly more than one job.
    assert_eq!(
        hint("对比 https://a.example 和 https://b.example"),
        DelegationHint::Yes
    );
    assert_eq!(
        hint("改这两段：\n```rust\nlet a = 1;\n```\n```rust\nlet b = 2;\n```"),
        DelegationHint::Yes
    );
    // No text at all is not a decision the gate may make.
    assert_eq!(hint("   "), DelegationHint::Unsure);
}

// ─── Roster writes behind `agent_admin` (self-evolution creation) ───────────
//
// The manual's creation recipe is "omit `id` to create", so every case below
// starts from the exact JSON the model sends — an `agent` object without an
// `id`. `SubAgent::id` carries `#[serde(default)]` for that, and the cores
// derive the real id (definition path for `llm`, a UUID for `cli`/`cloud`).

fn agent_from_json(raw: &str) -> SubAgent {
    serde_json::from_str(raw).expect("agent object parses without an id")
}

#[test]
fn a_cli_agent_is_created_without_an_id() {
    let dir = temp_agents_dir("create-cli");
    let path = dir.join("sub_agents.json");
    let agent = agent_from_json(
        r#"{"name":"OpenCode","description":"runs opencode","agent_type":"cli",
            "cli":{"command":" opencode ","args":["run","{prompt}"]}}"#,
    );
    assert!(agent.id.is_empty(), "the manual omits the id");

    let saved = save_sub_agent_core(&path, agent).expect("cli agent is created");
    assert!(!saved.id.trim().is_empty(), "the core derives an id");
    assert_eq!(saved.agent_type, AGENT_TYPE_CLI);
    assert_eq!(saved.cli.command, "opencode", "the command is trimmed");
    assert_eq!(saved.cli.prompt_via, "arg");
    assert!(saved.file.is_none(), "cli agents own no markdown file");
    assert!(!saved.enable_mcp, "MCP injection is an llm capability");

    let roster = load_sub_agent_list(&path);
    assert_eq!(roster.len(), 1);
    assert_eq!(roster[0].id, saved.id);
    assert!(
        !dir.join("agents").join("custom").exists(),
        "creating a cli agent must not create a definition folder"
    );
}

#[test]
fn a_cloud_agent_is_created_without_an_id_and_gets_defaults() {
    let dir = temp_agents_dir("create-cloud");
    let path = dir.join("sub_agents.json");
    let agent = agent_from_json(
        r#"{"name":"Image API","description":"renders one image","agent_type":"cloud",
            "cloud":{"endpoint":" https://api.example.com/v1/images "}}"#,
    );

    let saved = save_sub_agent_core(&path, agent).expect("cloud agent is created");
    assert!(!saved.id.trim().is_empty());
    assert_eq!(saved.agent_type, AGENT_TYPE_CLOUD);
    assert_eq!(saved.cloud.endpoint, "https://api.example.com/v1/images");
    assert_eq!(
        saved.cloud.poll_interval_seconds,
        default_poll_interval_seconds(),
        "a zero interval is replaced by the default"
    );
    assert!(saved.require_approval, "approval stays on when omitted");
}

#[test]
fn a_cli_agent_without_a_command_is_refused_and_writes_nothing() {
    let dir = temp_agents_dir("create-cli-bad");
    let path = dir.join("sub_agents.json");
    let agent = agent_from_json(r#"{"name":"Broken","agent_type":"cli"}"#);

    let err = save_sub_agent_core(&path, agent).unwrap_err();
    assert!(err.contains("needs a command"), "{err}");
    assert!(!path.exists(), "a refused save must not touch the roster file");
}

#[test]
fn a_cloud_agent_without_an_endpoint_is_refused() {
    let dir = temp_agents_dir("create-cloud-bad");
    let path = dir.join("sub_agents.json");
    let agent = agent_from_json(r#"{"name":"Broken","agent_type":"cloud"}"#);

    let err = save_sub_agent_core(&path, agent).unwrap_err();
    assert!(err.contains("needs an endpoint"), "{err}");
}

#[test]
fn an_llm_agent_writes_its_definition_and_derives_the_id() {
    let dir = temp_agents_dir("create-llm");
    let path = dir.join("sub_agents.json");
    let agent = agent_from_json(
        r#"{"name":"Code Reviewer","description":"reviews diffs","agent_type":"llm",
            "system_prompt":"You review diffs."}"#,
    );

    let saved = save_sub_agent_core(&path, agent).expect("llm agent is created");
    assert_eq!(saved.id, "custom/code-reviewer", "id follows the file path");
    let file = saved.file.clone().expect("a definition file is assigned");
    let body = std::fs::read_to_string(dir.join("agents").join(&file))
        .expect("the definition file was written");
    assert!(body.contains("You review diffs."), "{body}");
    assert_eq!(load_sub_agent_list(&path).len(), 1);
}

#[test]
fn an_llm_agent_cannot_be_converted_to_another_type() {
    let dir = temp_agents_dir("create-convert");
    let path = dir.join("sub_agents.json");
    let created = save_sub_agent_core(
        &path,
        agent_from_json(r#"{"name":"Reviewer","agent_type":"llm","system_prompt":"You review."}"#),
    )
    .expect("llm agent is created");

    let mut convert = agent_from_json(r#"{"name":"Reviewer","agent_type":"cli","cli":{"command":"opencode"}}"#);
    convert.id = created.id.clone();
    let err = save_sub_agent_core(&path, convert).unwrap_err();
    assert!(err.contains("cannot be changed"), "{err}");
}

#[test]
fn updating_a_cli_agent_replaces_the_entry_instead_of_duplicating_it() {
    let dir = temp_agents_dir("update-cli");
    let path = dir.join("sub_agents.json");
    let created = save_sub_agent_core(
        &path,
        agent_from_json(
            r#"{"name":"OpenCode","agent_type":"cli","cli":{"command":"opencode","args":["run"]}}"#,
        ),
    )
    .expect("cli agent is created");

    let mut update = agent_from_json(
        r#"{"name":"OpenCode","agent_type":"cli",
            "cli":{"command":"opencode","args":["run","{prompt}"],"default_timeout_seconds":60}}"#,
    );
    update.id = created.id.clone();
    let saved = save_sub_agent_core(&path, update).expect("the update lands");

    assert_eq!(saved.id, created.id, "the id is stable across updates");
    assert_eq!(saved.cli.args, vec!["run".to_string(), "{prompt}".to_string()]);
    assert_eq!(saved.cli.default_timeout_seconds, 60);
    assert_eq!(load_sub_agent_list(&path).len(), 1, "the roster did not grow");
}

#[test]
fn a_library_definition_cannot_be_deleted() {
    let dir = temp_agents_dir("delete-library");
    let path = dir.join("sub_agents.json");
    let root = files::agents_root(&path);
    files::write_definition(
        &root,
        "engineering/reviewer.md",
        &files::AgentDefinition {
            name: "Reviewer".to_string(),
            description: String::new(),
            emoji: None,
            color: None,
            prompt: "You review.".to_string(),
        },
    )
    .expect("library definition");

    let mut library = llm_agent("engineering/reviewer", "Reviewer");
    library.file = Some("engineering/reviewer.md".to_string());
    library.configured = true;
    let config = AgentsConfig {
        version: 99,
        agents: vec![library],
        orchestration: AgentOrchestration::default(),
        cli_agents: Vec::new(),
    };
    save_agents_config_file(&path, &config).expect("save config");

    let err = delete_sub_agent_core(&path, "engineering/reviewer").unwrap_err();
    assert!(err.contains("cannot be deleted"), "{err}");
    assert!(
        root.join("engineering/reviewer.md").exists(),
        "the library file must survive the refused delete"
    );
}
