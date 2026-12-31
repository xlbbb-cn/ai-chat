//! The IPC bridge's method surface: every method a plugin may call, at what
//! level, and the one line that forwards it into the app.
//!
//! **Generated file.** `scripts/gen-plugin-catalog.py` writes it from the real
//! `#[tauri::command]` signatures; the human decision — the level of every
//! command, the deny list, the handful of hand-written arms — lives in that
//! script and this template. Edit those, run
//! `python3 scripts/gen-plugin-catalog.py --emit`, and let this file follow: a
//! hand edit here is undone by the next regeneration.
//!
//! An arm calls the **same** `#[tauri::command]` body the webview calls
//! (`crate::ipc::<domain>::<name>`), reached through `app.state::<AppState>()`,
//! so the bridge cannot drift from the IPC layer: a command added to
//! `generate_handler!` without a level here fails
//! `every_command_has_a_level`.
//!
//! Adding a method: classify it in the generator. Argument types are inferred
//! from the command's own signature, so nothing is spelled out twice and a
//! renamed parameter breaks the build instead of the plugin.

use serde::Serialize;
use serde_json::Value;
use tauri::Manager;

use super::{Args, Caller, Level, MethodInfo};

/// Commands the bridge never forwards, whatever a manifest says.
///
/// Three groups, one reason each: the user's own decision gates
/// (`confirm_command` and `todo_ask_reply` answer *their* confirmation),
/// everything that rewrites the app's configuration / workspace / backups /
/// update / plugin packages, and everything that writes the capability
/// catalogue the model loads on its next turn (skills, sub-agents, MCP servers,
/// agent probes) — a plugin writing those would be feeding the
/// model's prompt from the side. `get_plugin_events` is here because
/// `drain: true` empties the *model's* event queue, and the two
/// `convert_*_mention` commands need a `Channel<T>` with no other end over the
/// bus. `call_plugin_page_tool` names its plugin in an argument, so bridging it
/// would let one plugin reach another plugin's tools.
pub const HARD_DENY: &[&str] = &[
    "app_export_backup",
    "app_import_backup",
    "asr_download_model",
    "asr_model_status",
    "backup_auto_status",
    "backup_list",
    "backup_restore_remote",
    "backup_run_now",
    "backup_test_connection",
    "call_plugin_page_tool",
    "confirm_command",
    "convert_document_mention",
    "convert_pdf_mention",
    "delete_mcp_server",
    "delete_plugin",
    "delete_skill",
    "delete_sub_agent",
    "download_update",
    "enter_voice_bar",
    "exit_voice_bar",
    "export_plugin_package",
    "forget_workspace",
    "get_plugin_bus_records",
    "get_plugin_events",
    "get_plugin_page",
    "import_catalog_items",
    "import_plugin_package",
    "mcp_start_stdio",
    "notify_turn_action",
    "open_update_file",
    "probe_agent_cli",
    "probe_agent_cloud",
    "reset_plugin_config",
    "resize_voice_bar",
    "save_agent_orchestration",
    "save_config",
    "save_mcp_server",
    "save_plugin_config",
    "save_plugin_ipc",
    "save_plugin_manifest",
    "save_skill",
    "save_skills_status",
    "save_soul",
    "save_sub_agent",
    "set_model_context_length",
    "set_window_vibrancy",
    "set_workspace_dir",
    "start_voice_dictation",
    "stop_voice_dictation",
    "todo_ask_reply",
];

/// Every method the bridge knows, with the level it is gated at.
const METHODS: &[MethodInfo] = &[
    MethodInfo { name: "get_agent_orchestration", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "get_agent_thread", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "list_agent_mentions", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "list_agent_missions", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "list_mission_bus_messages", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "list_sub_agents", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "publish_room_message", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "refresh_agent_index", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "send_agent_chat", level: Level::Turn, bridged: true, summary: "" },
    MethodInfo { name: "app_export_pdf", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "app_open_agents_dir", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "app_open_data_dir", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "app_open_issue_page", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "app_open_markdown", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "app_open_workspace_dir", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "app_open_workspace_tmp_dir", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "app_open_ws_data_dir", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "clear_chat_background", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "get_instance_info", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "is_debug_build", level: Level::Read, bridged: true, summary: "Whether this binary is a debug build (`debug_assertions`), which is also what decides if the logger writes anything at a" },
    MethodInfo { name: "read_chat_background", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "save_markdown_file", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "set_chat_background", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "use_default_chat_background", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "cancel_background_task", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "chat_completion", level: Level::Turn, bridged: true, summary: "" },
    MethodInfo { name: "get_active_todo_list", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "get_pending_confirm", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "get_pending_confirms", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "get_pending_todo_ask", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "get_pending_todo_asks", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "get_session_embedded_roles", level: Level::Read, bridged: true, summary: "The `+agent` roles embedded into a conversation — the snapshot its first send froze (`session_meta.embedded_roles`), emp" },
    MethodInfo { name: "get_session_model", level: Level::Read, bridged: true, summary: "The model a conversation is pinned to — the one its first request froze (`session_meta.model`), or `null` for a conversa" },
    MethodInfo { name: "get_session_sub_workspace", level: Level::Read, bridged: true, summary: "The composer `#` sub-workspace a conversation is pinned to (workspace relative), or `null` when it uses the whole worksp" },
    MethodInfo { name: "get_plan", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "get_session_plan_mode", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "plan_save_edit", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "set_session_plan_mode", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "get_research", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "get_session_research_mode", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "set_session_research_mode", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "get_turn_snapshot", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "inject_user_message", level: Level::Turn, bridged: true, summary: "" },
    MethodInfo { name: "list_active_turns", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "list_background_tasks", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "list_session_activity", level: Level::Read, bridged: true, summary: "What every conversation of this workspace is doing right now: the running turn, the files it holds, the ones it touched " },
    MethodInfo { name: "request_turn_stop_summary", level: Level::Turn, bridged: true, summary: "The graceful half of the Stop button: end this session's turn at its next request boundary with a progress summary inste" },
    MethodInfo { name: "stop_chat_completion", level: Level::Turn, bridged: true, summary: "" },
    MethodInfo { name: "fetch_model_metadata", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "fetch_models", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "get_config", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "provider_adapter_ids", level: Level::Read, bridged: true, summary: "Ids of the backend provider adapters (`src-tauri/src/providers/`), for the Settings panel's per-model override list." },
    MethodInfo { name: "read_soul", level: Level::Read, bridged: true, summary: "Read the current workspace's personality file (`<workspace>/.data/soul.md`)." },
    MethodInfo { name: "get_evolution_maintenance_state", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "get_review_queue_count", level: Level::Read, bridged: true, summary: "How many turns are waiting in the review queue — the empty-state face shows the number until the next completed maintena" },
    MethodInfo { name: "start_evolution_maintenance", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "stop_evolution_maintenance", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "app_open_figures_dir", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "save_figure", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "save_figure_html", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "clear_logs", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "compact_database", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "delete_history", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "delete_message", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "delete_messages_after", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "fork_session", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "get_interaction", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "get_session_stats", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "get_startup_maintenance_state", level: Level::Read, bridged: true, summary: "Where the launch-time database pass stands." },
    MethodInfo { name: "list_history_sessions", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "list_interactions", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "list_session_meta", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "load_row_reasoning", level: Level::Read, bridged: true, summary: "The full thinking text of one stored row." },
    MethodInfo { name: "load_rows_reasoning", level: Level::Read, bridged: true, summary: "Thinking text for a batch of stored rows." },
    MethodInfo { name: "load_row_tool_calls", level: Level::Read, bridged: true, summary: "The full tool-call list of one stored row." },
    MethodInfo { name: "load_session_messages", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "load_session_messages_page", level: Level::Read, bridged: true, summary: "One page of a conversation, oldest first — what the chat view mounts." },
    MethodInfo { name: "save_history", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "update_session_meta", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "list_import_catalog", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "clear_mcp_logs", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "get_mcp_logs", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "get_mcp_schema_costs", level: Level::Read, bridged: true, summary: "Prompt cost of each enabled server's tool schemas, as of the last turn that built the tool list." },
    MethodInfo { name: "list_mcp_servers", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "mcp_stop_stdio", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "test_mcp_server", level: Level::Write, bridged: true, summary: "`quiet` (skip the diagnostic-log write) is optional so an older client that only sends `{ server }` keeps working; the p" },
    MethodInfo { name: "dismiss_notify_card", level: Level::Write, bridged: true, summary: "One card leaves the stack — its own timer ran out, it was answered, or its gate closed." },
    MethodInfo { name: "focus_main_from_notify", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "hide_notify_card", level: Level::Write, bridged: true, summary: "Every card goes and the window hides — a plugin asking the card away." },
    MethodInfo { name: "refresh_notify_backdrop", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "show_notify_card", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "open_web_target", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "open_workspace_target", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "stat_workspace_paths", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "clear_plugin_logs", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "get_plugin_diagnostics", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "get_plugin_logs", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "list_plugins", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "reload_plugins", level: Level::Write, bridged: true, summary: "Re-read every `plugin.json` and retire the instances of plugins that are gone or disabled." },
    MethodInfo { name: "start_plugin", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "stop_plugin", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "get_plugin_config", level: Level::Read, bridged: true, summary: "The settings page of one plugin: a generic form, or the URL of its own page." },
    MethodInfo { name: "get_plugin_manager_state", level: Level::Read, bridged: true, summary: "Plugins, their instances, the bus endpoint and settings modes in one trip." },
    MethodInfo { name: "list_ipc_capabilities", level: Level::Read, bridged: true, summary: "The bridge's method table for the manager panel: every bridged verb with its level, category and the one-line summary, s" },
    MethodInfo { name: "get_user_injection_report", level: Level::Read, bridged: true, summary: "Per-request injection accounting for one conversation." },
    MethodInfo { name: "run_injection_probe", level: Level::Write, bridged: true, summary: "Probe the configured endpoint for a hidden system prompt / tool list." },
    MethodInfo { name: "filter_existing_skills", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "get_skills_status", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "list_skill_usage", level: Level::Read, bridged: true, summary: "Per-skill load counts from the turn archive (`turn_context.loaded_skills`): how many turns loaded each skill and when th" },
    MethodInfo { name: "list_skills", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "cancel_timer", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "get_sleep_lock_state", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "list_archived_skills", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "list_evolution_memory", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "list_serve_processes", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "list_timers", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "read_evolution_entry", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "snooze_timer", level: Level::Write, bridged: true, summary: "Snooze a timer that just fired — the alarm card's button." },
    MethodInfo { name: "stop_serve_process", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "check_update", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "get_app_version", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "open_release_page", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "reveal_update_file", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "convertible_extensions", level: Level::Read, bridged: true, summary: "Extensions the composer may offer as a convertible `@file` mention: the built-ins plus whatever an enabled parser plugin" },
    MethodInfo { name: "create_workspace_folder", level: Level::Write, bridged: true, summary: "Create the sub-workspace folder the composer's `#` popup named (a no-op when it already exists) and return its workspace" },
    MethodInfo { name: "get_workspace_dir", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "import_workspace_paths", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "list_workspace_dirs", level: Level::Read, bridged: true, summary: "Folders the composer's `#` popup can offer as a sub-workspace." },
    MethodInfo { name: "list_workspace_files", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "read_workspace_file_bytes", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "read_workspace_file_range", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "read_workspace_image", level: Level::Read, bridged: true, summary: "" },
    MethodInfo { name: "save_pasted_file", level: Level::Write, bridged: true, summary: "" },
    MethodInfo { name: "workspace_git_branches", level: Level::Read, bridged: true, summary: "The local branches the titlebar's branch switcher offers." },
    MethodInfo { name: "workspace_git_head", level: Level::Read, bridged: true, summary: "The branch (or detached commit) the workspace's git repository has checked out — the titlebar's branch mark." },
    MethodInfo { name: "workspace_git_switch", level: Level::Write, bridged: true, summary: "Check out one local branch (`git switch`)." },
    MethodInfo { name: "workspace_history_entries", level: Level::Read, bridged: true, summary: "" },
];

/// The whole table (`ipc.status`, the manager panel, the coverage test).
pub fn methods() -> &'static [MethodInfo] {
    METHODS
}

/// The level a name is declared at, or `None` when nothing here knows it.
pub fn level_of(name: &str) -> Option<Level> {
    if HARD_DENY.contains(&name) {
        return Some(Level::Denied);
    }
    METHODS.iter().find(|info| info.name == name).map(|info| info.level)
}

/// Is this method's level implemented, or only declared for a later phase?
pub fn is_bridged(name: &str) -> bool {
    METHODS
        .iter()
        .find(|info| info.name == name)
        .map(|info| info.bridged)
        .unwrap_or(false)
}

/// Forward one call. `ipc.status` never reaches here: it describes the bridge
/// itself and lives in `bridge.rs`.
pub async fn dispatch(caller: &Caller, args: &Args, method: &str) -> Result<Value, String> {
    match method {
        // ── agents ──
        "get_agent_orchestration" => json_ok(crate::ipc::agents::get_agent_orchestration(caller.state()?)),
        "get_agent_thread" => json_try(crate::ipc::agents::get_agent_thread(args.req("agent_id")?, args.opt("limit")?, caller.app()?.clone()).await),
        "list_agent_mentions" => json_ok(crate::ipc::agents::list_agent_mentions(caller.state()?)),
        "list_agent_missions" => json_try(crate::ipc::agents::list_agent_missions(args.req("session_id")?, caller.app()?.clone()).await),
        "list_mission_bus_messages" => json_try(crate::ipc::agents::list_mission_bus_messages(args.req("mission_id")?, args.opt("limit")?, caller.app()?.clone()).await),
        "list_sub_agents" => json_ok(crate::ipc::agents::list_sub_agents(caller.state()?)),
        "publish_room_message" => json_try(crate::ipc::agents::publish_room_message(args.req("bus_id")?, args.req("topic")?, args.req("body")?, caller.app()?.clone()).await),
        "refresh_agent_index" => json_try(crate::ipc::agents::refresh_agent_index(caller.state()?)),
        "send_agent_chat" => json_try(crate::ipc::agents::send_agent_chat(args.req("agent_id")?, args.req("text")?, args.opt("session_id")?, caller.app()?.clone()).await),
        // ── app ──
        "app_export_pdf" => json_try(crate::ipc::app::app_export_pdf(args.req("html")?, args.req("out_path")?).await),
        "app_open_agents_dir" => json_try(crate::ipc::app::app_open_agents_dir(caller.app()?.clone())),
        "app_open_data_dir" => json_ok(crate::ipc::app::app_open_data_dir(caller.app()?.clone())),
        "app_open_issue_page" => json_try(crate::ipc::app::app_open_issue_page(caller.app()?.clone())),
        "app_open_markdown" => json_ok(crate::ipc::app::app_open_markdown(caller.app()?.clone(), args.req("path")?)),
        "app_open_workspace_dir" => json_try(crate::ipc::app::app_open_workspace_dir(caller.app()?.clone())),
        "app_open_workspace_tmp_dir" => json_try(crate::ipc::app::app_open_workspace_tmp_dir(caller.app()?.clone())),
        "app_open_ws_data_dir" => json_try(crate::ipc::app::app_open_ws_data_dir(caller.app()?.clone())),
        "clear_chat_background" => json_try(crate::ipc::app::clear_chat_background(caller.app()?.clone(), caller.state()?)),
        "get_instance_info" => json_ok(crate::ipc::app::get_instance_info(caller.state()?)),
        "is_debug_build" => json_ok(crate::ipc::app::is_debug_build()),
        "read_chat_background" => json_ok(crate::ipc::app::read_chat_background(caller.app()?.clone(), caller.state()?)),
        "save_markdown_file" => json_try(crate::ipc::app::save_markdown_file(args.req("path")?, args.req("content")?)),
        "set_chat_background" => json_try(crate::ipc::app::set_chat_background(caller.app()?.clone(), caller.state()?, args.req("source_path")?)),
        "use_default_chat_background" => json_try(crate::ipc::app::use_default_chat_background(caller.app()?.clone(), caller.state()?)),
        // ── chat ──
        "cancel_background_task" => json_try(crate::ipc::chat::cancel_background_task(args.req("task_id")?, caller.state()?)),
        "chat_completion" => json_try(crate::ipc::chat::chat_completion(caller.app()?.clone(), args.req("messages")?, args.req("skill_ids")?, args.req("session_id")?, args.opt("model_override")?, args.opt("use_agents")?, args.opt("auto_plan")?, args.opt("embedded_agent_ids")?, args.opt("sub_workspace")?, args.opt("turn_id")?, args.opt("context_row_id")?, args.opt("voice_input")?, caller.state()?).await),
        "get_active_todo_list" => json_try(crate::ipc::chat::get_active_todo_list(caller.app()?.clone(), args.req("session_id")?)),
        "get_pending_confirm" => json_ok(crate::ipc::chat::get_pending_confirm(caller.state()?, args.opt("session_id")?)),
        "get_pending_confirms" => json_ok(crate::ipc::chat::get_pending_confirms(caller.state()?)),
        "get_pending_todo_ask" => json_ok(crate::ipc::chat::get_pending_todo_ask(caller.state()?, args.opt("session_id")?)),
        "get_pending_todo_asks" => json_ok(crate::ipc::chat::get_pending_todo_asks(caller.state()?)),
        "get_session_embedded_roles" => json_ok(crate::ipc::chat::get_session_embedded_roles(args.req("session_id")?, caller.app()?.clone()).await),
        "get_session_model" => json_ok(crate::ipc::chat::get_session_model(args.req("session_id")?, caller.app()?.clone()).await),
        "get_session_sub_workspace" => json_ok(crate::ipc::chat::get_session_sub_workspace(args.req("session_id")?, caller.app()?.clone()).await),
        // ── plan mode ──
        "get_plan" => json_ok(crate::ipc::plan::get_plan(args.req("session_id")?, caller.app()?.clone()).await),
        "get_session_plan_mode" => json_ok(crate::ipc::plan::get_session_plan_mode(args.req("session_id")?, caller.app()?.clone()).await),
        "plan_save_edit" => json_try(crate::ipc::plan::plan_save_edit(args.req("session_id")?, args.req("content")?, caller.app()?.clone()).await),
        "set_session_plan_mode" => json_try(crate::ipc::plan::set_session_plan_mode(args.req("session_id")?, args.req::<bool>("enabled")?, caller.app()?.clone()).await),
        // ── research mode ──
        "get_research" => json_ok(crate::ipc::research::get_research(args.req("session_id")?, caller.app()?.clone()).await),
        "get_session_research_mode" => json_ok(crate::ipc::research::get_session_research_mode(args.req("session_id")?, caller.app()?.clone()).await),
        "set_session_research_mode" => json_try(crate::ipc::research::set_session_research_mode(args.req("session_id")?, args.req::<bool>("enabled")?, caller.app()?.clone()).await),
        "get_turn_snapshot" => json_ok(crate::ipc::chat::get_turn_snapshot(args.req("session_id")?, caller.state()?)),
        "inject_user_message" => json_ok(crate::ipc::chat::inject_user_message(args.req("session_id")?, args.req("id")?, args.req("text")?, caller.state()?)),
        "list_active_turns" => json_ok(crate::ipc::chat::list_active_turns(caller.state()?)),
        "list_background_tasks" => json_ok(crate::ipc::chat::list_background_tasks(args.opt("session_id")?, caller.state()?)),
        "list_session_activity" => json_ok(crate::ipc::chat::list_session_activity(caller.app()?.clone(), args.opt("viewer")?).await),
        "request_turn_stop_summary" => json_ok(crate::ipc::chat::request_turn_stop_summary(caller.app()?.clone(), args.req("session_id")?, caller.state()?)),
        "stop_chat_completion" => json_ok(crate::ipc::chat::stop_chat_completion(caller.app()?.clone(), args.req("session_id")?, caller.state()?)),
        // ── config ──
        "fetch_model_metadata" => json_try(crate::ipc::config::fetch_model_metadata(caller.app()?.clone(), args.opt("force")?).await),
        "fetch_models" => json_try(crate::ipc::config::fetch_models(caller.state()?, args.opt("api_base_url")?, args.opt("api_key")?, args.opt("custom_headers")?, args.opt("model_patterns")?).await),
        "get_config" => json_ok(redact_config(crate::get_config(caller.state()?))),
        "provider_adapter_ids" => json_ok(crate::ipc::config::provider_adapter_ids()),
        "read_soul" => json_ok(crate::ipc::config::read_soul(caller.state()?)),
        // ── evolution ──
        "get_evolution_maintenance_state" => json_ok(crate::ipc::evolution::get_evolution_maintenance_state(caller.state()?)),
        "get_review_queue_count" => json_ok(crate::ipc::evolution::get_review_queue_count(caller.state()?)),
        "start_evolution_maintenance" => json_try(crate::ipc::evolution::start_evolution_maintenance(caller.app()?.clone(), caller.state()?, args.opt("model_override")?)),
        "stop_evolution_maintenance" => json_ok(crate::ipc::evolution::stop_evolution_maintenance(caller.state()?)),
        // ── figures ──
        "app_open_figures_dir" => json_try(crate::ipc::figures::app_open_figures_dir(caller.app()?.clone())),
        "save_figure" => json_try(crate::ipc::figures::save_figure(caller.state()?, args.req("id")?, args.req("png_base64")?)),
        "save_figure_html" => json_try(crate::ipc::figures::save_figure_html(caller.state()?, args.req("id")?, args.req("html")?)),
        // ── history ──
        "clear_logs" => json_try(crate::ipc::history::clear_logs(caller.app()?.clone()).await),
        "compact_database" => json_try(crate::ipc::history::compact_database(caller.app()?.clone(), caller.state()?).await),
        "delete_history" => json_try(crate::ipc::history::delete_history(args.req("session_id")?, caller.app()?.clone()).await),
        "delete_message" => json_try(crate::ipc::history::delete_message(args.req("message_id")?, caller.app()?.clone()).await),
        "delete_messages_after" => json_try(crate::ipc::history::delete_messages_after(args.req("session_id")?, args.req("after_message_id")?, caller.app()?.clone()).await),
        "fork_session" => json_try(crate::ipc::history::fork_session(args.req("source_session_id")?, args.req("new_session_id")?, args.req("up_to_message_id")?, caller.app()?.clone()).await),
        "get_interaction" => json_try(crate::ipc::history::get_interaction(args.req("id")?, caller.app()?.clone()).await),
        "get_session_stats" => json_try(crate::ipc::history::get_session_stats(args.req("session_id")?, caller.app()?.clone()).await),
        "get_startup_maintenance_state" => json_ok(crate::ipc::history::get_startup_maintenance_state(caller.state()?)),
        "list_history_sessions" => json_try(crate::ipc::history::list_history_sessions(args.opt("keyword")?, caller.app()?.clone()).await),
        "list_interactions" => json_try(crate::ipc::history::list_interactions(args.req("session_id")?, caller.app()?.clone()).await),
        "list_session_meta" => json_try(crate::ipc::history::list_session_meta(caller.app()?.clone()).await),
        "load_row_reasoning" => json_try(crate::ipc::history::load_row_reasoning(args.req("row_id")?, caller.app()?.clone()).await),
        "load_rows_reasoning" => json_try(crate::ipc::history::load_rows_reasoning(args.req("row_ids")?, caller.app()?.clone()).await),
        "load_row_tool_calls" => json_try(crate::ipc::history::load_row_tool_calls(args.req("row_id")?, caller.app()?.clone()).await),
        "load_session_messages" => json_ok(paginate_history(crate::ipc::history::load_session_messages(args.req("session_id")?, caller.app()?.clone()).await, args)),
        "load_session_messages_page" => json_try(crate::ipc::history::load_session_messages_page(args.req("session_id")?, args.opt("before_id")?, args.opt("limit")?, caller.app()?.clone()).await),
        "save_history" => json_try(crate::ipc::history::save_history(args.req("session_id")?, args.req("role")?, args.req("content")?, args.opt("tool_calls")?, args.opt("reasoning_content")?, args.opt("attachments")?, args.opt("injections")?, args.opt("error")?, args.opt("status")?, args.opt("usage_meta")?, args.opt("turn_id")?, caller.app()?.clone()).await),
        "update_session_meta" => json_try(crate::ipc::history::update_session_meta(args.req("session_id")?, args.opt("title")?, args.opt("favorite")?, args.opt("archived")?, caller.app()?.clone()).await),
        // ── import ──
        "list_import_catalog" => json_try(crate::ipc::import::list_import_catalog(caller.state()?, args.req("source")?).await),
        // ── mcp ──
        "clear_mcp_logs" => json_ok(crate::ipc::mcp::clear_mcp_logs(caller.state()?, args.req("id")?)),
        "get_mcp_logs" => json_ok(crate::ipc::mcp::get_mcp_logs(caller.state()?, args.req("id")?)),
        "get_mcp_schema_costs" => json_ok(crate::ipc::mcp::get_mcp_schema_costs(caller.state()?)),
        "list_mcp_servers" => json_ok(redact_mcp_servers(crate::ipc::mcp::list_mcp_servers(caller.state()?))),
        "mcp_stop_stdio" => json_try(crate::ipc::mcp::mcp_stop_stdio(caller.state()?, args.req("server_id")?).await),
        "test_mcp_server" => json_try(crate::ipc::mcp::test_mcp_server(caller.state()?, args.req("server")?, args.opt("quiet")?).await),
        // ── notify ──
        "dismiss_notify_card" => json_ok(crate::ipc::notify::dismiss_notify_card(caller.app()?.clone(), args.req("card_id")?)),
        "focus_main_from_notify" => json_ok(focus_main_from_notify(caller.app()?)),
        "hide_notify_card" => json_ok(hide_notify_card(caller.app()?)),
        "refresh_notify_backdrop" => json_ok(crate::ipc::notify::refresh_notify_backdrop(caller.app()?.clone(), args.opt("dark")?)),
        // `session_id` is optional over the bridge: a card that names a
        // conversation is opened by its click, a nameless one only restores
        // the window. A plugin's card carries no gate actions: the inline
        // answers belong to the app's own pending gates, and a plugin cannot
        // reach those.
        "show_notify_card" => json_try(crate::ipc::notify::show_notify_card(caller.app()?.clone(), args.req("title")?, args.req("body")?, args.req("kind")?, args.opt("session_id")?, None, None).await),
        // ── open_target ──
        "open_web_target" => json_try(crate::ipc::open_target::open_web_target(caller.app()?.clone(), args.req("url")?)),
        "open_workspace_target" => json_try(crate::ipc::open_target::open_workspace_target(caller.app()?.clone(), caller.state()?, args.req("path")?, args.req("mode")?)),
        "stat_workspace_paths" => json_ok(crate::ipc::open_target::stat_workspace_paths(caller.state()?, args.req("paths")?)),
        // ── plugins ──
        "clear_plugin_logs" => json_ok(crate::ipc::plugins::clear_plugin_logs(caller.state()?, args.req("plugin_id")?)),
        "get_plugin_diagnostics" => json_try(crate::ipc::plugins::get_plugin_diagnostics(caller.state()?).await),
        "get_plugin_logs" => json_ok(crate::ipc::plugins::get_plugin_logs(caller.state()?, caller.plugin.clone(), args.opt("limit")?)),
        "list_plugins" => json_ok(crate::ipc::plugins::list_plugins(caller.state()?)),
        "reload_plugins" => json_try(crate::ipc::plugins::reload_plugins(caller.state()?).await),
        "start_plugin" => json_try(crate::ipc::plugins::start_plugin(caller.state()?, args.req("id")?).await),
        "stop_plugin" => json_try(crate::ipc::plugins::stop_plugin(caller.state()?, args.req("id")?).await),
        // ── plugins_config ──
        "get_plugin_config" => json_try(crate::ipc::plugins_config::get_plugin_config(caller.state()?, caller.plugin.clone())),
        "get_plugin_manager_state" => json_try(crate::ipc::plugins_config::get_plugin_manager_state(caller.state()?).await),
        "list_ipc_capabilities" => json_ok(crate::ipc::plugins_config::list_ipc_capabilities()),
        // ── security ──
        "get_user_injection_report" => json_try(crate::ipc::security::get_user_injection_report(caller.state()?, args.req("session_id")?, args.opt("limit")?, args.opt("threshold")?)),
        "run_injection_probe" => json_try(crate::ipc::security::run_injection_probe(caller.state()?, args.opt("api_base_url")?, args.opt("api_key")?, args.opt("model")?, args.opt("custom_headers")?, args.opt("include_dump")?).await),
        // ── skills ──
        "filter_existing_skills" => json_ok(crate::ipc::skills::filter_existing_skills(caller.state()?, args.req("names")?)),
        "get_skills_status" => json_ok(crate::ipc::skills::get_skills_status(caller.state()?)),
        "list_skill_usage" => json_ok(crate::ipc::skills::list_skill_usage(caller.state()?)),
        "list_skills" => json_ok(crate::ipc::skills::list_skills(caller.state()?)),
        // ── tools ──
        "cancel_timer" => json_try(crate::ipc::tools::cancel_timer(caller.app()?.clone(), args.req("id")?)),
        "get_sleep_lock_state" => json_ok(crate::ipc::tools::get_sleep_lock_state(caller.app()?.state::<crate::tools::timer::SleepLock>())),
        "list_archived_skills" => json_ok(crate::ipc::tools::list_archived_skills(caller.state()?)),
        "list_evolution_memory" => json_ok(crate::ipc::tools::list_evolution_memory(caller.state()?)),
        "list_serve_processes" => json_ok(crate::ipc::tools::list_serve_processes(caller.state()?)),
        "list_timers" => json_ok(crate::ipc::tools::list_timers(caller.app()?.state::<crate::tools::timer::TimerRegistry>())),
        "read_evolution_entry" => json_try(crate::ipc::tools::read_evolution_entry(caller.state()?, args.req("key")?)),
        "snooze_timer" => json_try(crate::ipc::tools::snooze_timer(caller.app()?.clone(), args.req("timer_id")?)),
        "stop_serve_process" => json_ok(crate::ipc::tools::stop_serve_process(caller.state()?, args.req("serve_id")?)),
        // ── update ──
        "check_update" => json_try(crate::ipc::update::check_update(caller.app()?.clone(), caller.state()?, args.opt("include_prerelease")?).await),
        "get_app_version" => json_ok(crate::ipc::update::get_app_version(caller.app()?.clone())),
        "open_release_page" => json_try(crate::ipc::update::open_release_page(caller.app()?.clone(), args.req("url")?)),
        "reveal_update_file" => json_try(crate::ipc::update::reveal_update_file(caller.app()?.clone(), args.req("path")?)),
        // ── workspace ──
        "convertible_extensions" => json_try(crate::ipc::workspace::convertible_extensions(caller.state()?)),
        "create_workspace_folder" => json_try(crate::ipc::workspace::create_workspace_folder(caller.state()?, args.req("path")?).await),
        "get_workspace_dir" => json_ok(crate::ipc::workspace::get_workspace_dir(caller.state()?)),
        "import_workspace_paths" => json_try(crate::ipc::workspace::import_workspace_paths(caller.state()?, args.req("paths")?).await),
        "list_workspace_dirs" => json_try(crate::ipc::workspace::list_workspace_dirs(caller.state()?).await),
        "list_workspace_files" => json_try(crate::ipc::workspace::list_workspace_files(caller.state()?, args.opt("under")?).await),
        "read_workspace_file_bytes" => json_try(crate::ipc::workspace::read_workspace_file_bytes(caller.state()?, args.req("path")?).await),
        "read_workspace_file_range" => json_try(crate::ipc::workspace::read_workspace_file_range(caller.state()?, args.req("path")?, args.opt("start_line")?, args.opt("end_line")?).await),
        "read_workspace_image" => json_try(crate::ipc::workspace::read_workspace_image(caller.state()?, args.req("path")?).await),
        "save_pasted_file" => json_try(crate::ipc::workspace::save_pasted_file(caller.state()?, args.req("name")?, args.req("data_base64")?).await),
        "workspace_git_branches" => json_try(crate::ipc::workspace::workspace_git_branches(caller.state()?).await),
        "workspace_git_head" => json_try(crate::ipc::workspace::workspace_git_head(caller.state()?).await),
        "workspace_git_switch" => json_try(crate::ipc::workspace::workspace_git_switch(caller.state()?, args.req("branch")?).await),
        "workspace_history_entries" => json_ok(crate::ipc::workspace::workspace_history_entries(caller.state()?)),
        other => Err(format!("unknown bridge method '{other}'")),
    }
}

fn json_try<T: Serialize>(result: Result<T, String>) -> Result<Value, String> {
    json_ok(result?)
}

fn json_ok<T: Serialize>(value: T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|err| format!("could not encode the result: {err}"))
}

/// The webview passes its own `notify` card window; over the bridge there is no
/// window to pass, so hide the card by label and focus the main frame.
fn focus_main_from_notify(app: &tauri::AppHandle) -> Value {
    if let Some(card) = app.get_webview_window(crate::notify::NOTIFY_WINDOW) {
        let _ = card.hide();
    }
    crate::focus_main_window(app);
    Value::Null
}

/// Same as `focus_main_from_notify`, without the focus: the caller only wants
/// the card gone.
fn hide_notify_card(app: &tauri::AppHandle) -> Value {
    if let Some(card) = app.get_webview_window(crate::notify::NOTIFY_WINDOW) {
        let _ = card.hide();
    }
    Value::Null
}

// ─── Large reads: bounded ───────────────────────────────────────────────────

/// Upper bound on the rows one bridged history read returns. A conversation
/// runs to thousands of rows; at 120 calls a minute an unbounded read is a
/// fire hose, and the budget counts calls, not bytes.
const HISTORY_MAX_ROWS: usize = 2000;
/// Rows a bridged read returns when the caller names no `limit`.
pub(super) const HISTORY_DEFAULT_ROWS: usize = 200;
/// One row's `content` is cut to this many bytes (on a char boundary) so a
/// single pasted log does not carry the whole budget by itself. The window's
/// own read is not touched.
const HISTORY_MAX_CONTENT_BYTES: usize = 256 * 1024;

/// `limit` / `before` as every paginated read takes them: `limit` is clamped
/// to `[1, HISTORY_MAX_ROWS]` and defaults to `default`; `before` is a row id —
/// only rows with a smaller id are returned.
pub(super) fn page_args(args: &Args, default: usize) -> Result<(usize, Option<i64>), String> {
    let limit: usize = match args.opt("limit")? {
        Some(n) => n,
        None => default,
    };
    if limit == 0 {
        return Err("limit must be at least 1".into());
    }
    let limit = limit.min(HISTORY_MAX_ROWS);
    let before: Option<i64> = args.opt("before")?;
    Ok((limit, before))
}

/// Keep the `limit` rows with the largest id (the newest part of the
/// conversation) that are below `before`, in stored order.
pub(super) fn take_newest(
    records: Vec<crate::db::HistoryRecord>,
    limit: usize,
    before: Option<i64>,
) -> Vec<crate::db::HistoryRecord> {
    let mut kept: Vec<crate::db::HistoryRecord> = records
        .into_iter()
        .filter(|row| before.map_or(true, |b| row.id < b))
        .collect();
    if kept.len() > limit {
        kept.drain(..kept.len() - limit);
    }
    kept
}

/// Cut one text column on a char boundary.
fn cap_bytes(text: &mut String, max: usize) -> bool {
    if text.len() <= max {
        return false;
    }
    let mut end = max;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    true
}

/// The window's `load_session_messages` for a plugin: the same rows, newest
/// `limit` of them, each `content` capped. `before` walks backwards.
/// Answers an object (not the window's bare array) so the page carries its own
/// `total` / `truncated` / `oldest_id` — a plugin paging with the window's
/// shape would have no way to tell a short page from the end.
fn paginate_history(
    records: Result<Vec<crate::db::HistoryRecord>, String>,
    args: &Args,
) -> Result<Value, String> {
    let (limit, before) = page_args(args, HISTORY_DEFAULT_ROWS)?;
    let all = records?;
    let total = all.len();
    let first_id = all.first().map(|row| row.id);
    let mut page = take_newest(all, limit, before);
    let mut capped = 0usize;
    for row in &mut page {
        if cap_bytes(&mut row.content, HISTORY_MAX_CONTENT_BYTES) {
            capped += 1;
        }
    }
    let oldest_id = page.first().map(|row| row.id);
    // The caller cannot tell "short page" from "last page" by count alone
    // when it paged with `before`: say so by the ids.
    let truncated = oldest_id.zip(first_id).map_or(false, |(oldest, first)| oldest > first);
    Ok(serde_json::json!({
        "count": page.len(),
        "total": total,
        "limit": limit,
        "before": before,
        "oldest_id": oldest_id,
        "truncated": truncated,
        "content_capped": capped,
        "messages": page,
    }))
}

/// A plugin sees which MCP servers exist and how they are reached, never the
/// secrets in them: every bearer token and every environment *value* is
/// blanked. The keys stay — "which variable names does this server read" is
/// the question a plugin asks, and a value is the one part of an env map that
/// is always a credential or always harmless, with nothing in between.
fn redact_mcp_servers(servers: Vec<crate::mcp::McpServer>) -> Value {
    let Ok(mut value) = serde_json::to_value(&servers) else {
        return Value::Null;
    };
    if let Some(list) = value.as_array_mut() {
        for server in list {
            let Some(map) = server.as_object_mut() else { continue };
            if map.contains_key("auth_token") {
                map.insert("auth_token".to_string(), Value::String(String::new()));
            }
            if let Some(env) = map.get_mut("env").and_then(Value::as_object_mut) {
                for (_key, v) in env.iter_mut() {
                    *v = Value::String(String::new());
                }
            }
        }
    }
    value
}

/// A plugin sees the *shape* of the settings, never the credentials in them:
/// the key and every custom header value are blanked. A plugin that needs to
/// reach the endpoint has its own settings for that — and it could read the file
/// anyway, so this is a least-privilege default, not a boundary.
fn redact_config(config: crate::AppConfig) -> Value {
    let Ok(mut value) = serde_json::to_value(&config) else {
        return Value::Null;
    };
    if let Some(map) = value.as_object_mut() {
        map.insert("api_key".to_string(), Value::String(String::new()));
        if let Some(headers) = map.get_mut("custom_headers").and_then(Value::as_array_mut) {
            for header in headers {
                if let Some(entry) = header.as_object_mut() {
                    if entry.contains_key("value") {
                        entry.insert("value".to_string(), Value::String(String::new()));
                    }
                }
            }
        }
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every command `generate_handler!` registers must have a level here. A
    /// command added without one is invisible to the bridge, and nothing else
    /// would say so — this is the direction that keeps the surface complete.
    #[test]
    fn every_command_has_a_level() {
        for name in handler_names() {
            assert!(
                level_of(&name).is_some(),
                "'{name}' is in generate_handler! but has no level in catalog.rs"
            );
        }
    }

    /// …and the other direction: a level for a name that is not a command is a
    /// typo that would deny nothing while looking like policy.
    #[test]
    fn every_level_names_a_real_command() {
        let handlers = handler_names();
        for info in methods() {
            assert!(
                handlers.iter().any(|name| name.as_str() == info.name),
                "'{}' is not a command",
                info.name
            );
        }
        for name in HARD_DENY {
            assert!(
                handlers.iter().any(|handler| handler.as_str() == *name),
                "'{name}' is not a command"
            );
        }
    }

    /// A declared method with no arm answers "unknown bridge method" at
    /// runtime while `ipc.status` advertises it — the one inconsistency a
    /// reader would never see. Every level is bridged now; a new one must land
    /// with its arm (or be declared `bridged: false` on purpose, which `gate`
    /// then refuses instead of failing obscurely).
    #[test]
    fn every_declared_method_is_bridged() {
        for info in methods() {
            assert!(
                info.bridged,
                "'{}' is declared at the {:?} level but has no arm",
                info.name, info.level
            );
        }
    }


    #[test]
    fn no_name_is_declared_twice_or_denied_twice() {
        for info in methods() {
            let repeats = methods().iter().filter(|other| other.name == info.name).count();
            assert_eq!(repeats, 1, "{} is declared {repeats} times", info.name);
            assert!(
                !HARD_DENY.contains(&info.name),
                "{} is both denied and declared",
                info.name
            );
        }
        let unique: std::collections::HashSet<_> = HARD_DENY.iter().collect();
        assert_eq!(unique.len(), HARD_DENY.len(), "a name is denied twice");
    }

    /// The names in `tauri::generate_handler![…]`, straight out of `lib.rs`.
    // ─── Large reads: bounded ───────────────────────────────────────────────

    /// A stored row with only what the page functions read.
    fn row(id: i64, content: &str) -> crate::db::HistoryRecord {
        crate::db::HistoryRecord {
            id,
            session_id: "s".into(),
            role: "user".into(),
            content: content.into(),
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
        }
    }

    fn rows(n: i64) -> Vec<crate::db::HistoryRecord> {
        (1..=n).map(|id| row(id, &format!("m{id}"))).collect()
    }

    #[test]
    fn a_page_is_the_newest_rows_in_stored_order() {
        let page = take_newest(rows(10), 3, None);
        let ids: Vec<i64> = page.iter().map(|r| r.id).collect();
        assert_eq!(ids, vec![8, 9, 10]);
    }

    #[test]
    fn before_walks_backwards_and_never_crosses_itself() {
        let page = take_newest(rows(10), 3, Some(8));
        let ids: Vec<i64> = page.iter().map(|r| r.id).collect();
        assert_eq!(ids, vec![5, 6, 7]);
        // A page that runs into the start is short, not an error.
        let first = take_newest(rows(10), 3, Some(3));
        assert_eq!(first.iter().map(|r| r.id).collect::<Vec<_>>(), vec![1, 2]);
    }

    #[test]
    fn limit_defaults_and_is_clamped() {
        let args = Args::new(serde_json::json!({}));
        assert_eq!(page_args(&args, HISTORY_DEFAULT_ROWS).unwrap(), (HISTORY_DEFAULT_ROWS, None));
        let args = Args::new(serde_json::json!({ "limit": 99_999, "before": 50 }));
        assert_eq!(page_args(&args, 1).unwrap(), (HISTORY_MAX_ROWS, Some(50)));
        let args = Args::new(serde_json::json!({ "limit": 0 }));
        assert!(page_args(&args, 1).unwrap_err().contains("at least 1"));
    }

    #[test]
    fn a_full_history_read_is_cut_to_a_page_and_says_so() {
        let args = Args::new(serde_json::json!({ "limit": 4 }));
        let out = paginate_history(Ok(rows(10)), &args).unwrap();
        assert_eq!(out["count"], 4);
        assert_eq!(out["total"], 10);
        assert_eq!(out["oldest_id"], 7);
        assert_eq!(out["truncated"], true);
        // The last page back: rows 1..=4, nothing earlier.
        let args = Args::new(serde_json::json!({ "limit": 4, "before": 7 }));
        let out = paginate_history(Ok(rows(10)), &args).unwrap();
        assert_eq!(out["oldest_id"], 3);
        assert_eq!(out["truncated"], true);
        let args = Args::new(serde_json::json!({ "limit": 4, "before": 3 }));
        let out = paginate_history(Ok(rows(10)), &args).unwrap();
        assert_eq!(out["count"], 2);
        assert_eq!(out["truncated"], false);
    }

    #[test]
    fn one_row_is_capped_on_a_character_boundary() {
        let long: String = "你".repeat(HISTORY_MAX_CONTENT_BYTES / 3 + 10);
        let mut records = vec![row(1, &long), row(2, "short")];
        let mut capped = 0;
        for r in &mut records {
            if cap_bytes(&mut r.content, HISTORY_MAX_CONTENT_BYTES) {
                capped += 1;
            }
        }
        assert_eq!(capped, 1);
        assert!(records[0].content.len() <= HISTORY_MAX_CONTENT_BYTES);
        // Not a broken character: the cut text still parses as UTF-8 text.
        assert!(records[0].content.chars().all(|c| c == '你'));
        assert_eq!(records[1].content, "short");
    }

    #[test]
    fn mcp_credentials_are_blanked_but_the_shape_stays() {
        let server = crate::mcp::McpServer {
            id: "fs".into(),
            name: "Files".into(),
            transport: Default::default(),
            command: "node".into(),
            args: vec!["server.cjs".into()],
            env: [("API_KEY".to_string(), "sk-live".to_string())].into_iter().collect(),
            url: String::new(),
            auth_token: "bearer-123".into(),
            enabled: true,
            source: String::new(),
            definition_path: String::new(),
        };
        let out = redact_mcp_servers(vec![server]);
        let first = &out.as_array().unwrap()[0];
        assert_eq!(first["auth_token"], "");
        assert_eq!(first["env"]["API_KEY"], "");
        assert_eq!(first["command"], "node");
        assert_eq!(first["args"][0], "server.cjs");
        assert_eq!(first["name"], "Files");
    }

    fn handler_names() -> Vec<String> {
        let lib = include_str!("../../lib.rs");
        let start = lib.find("tauri::generate_handler![").expect("handler list");
        let rest = &lib[start..];
        let end = rest.find("])").expect("handler list end");
        // The handler block is annotated in groups. A comment holds commas and
        // ordinary words, so it has to go before splitting — otherwise
        // `// … folders, backups, PDF export …` yields a command named `backups`.
        let body = rest[..end]
            .lines()
            .map(|line| line.split("//").next().unwrap_or(""))
            .collect::<Vec<_>>()
            .join("\n");
        body.split(',')
            .map(|entry| entry.trim().rsplit("::").next().unwrap_or("").trim().to_string())
            .filter(|name| !name.is_empty() && name.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_'))
            .collect()
    }
}
