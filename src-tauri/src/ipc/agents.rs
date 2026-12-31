//! Commands for `agents` — thin forwarders to the domain modules.
//!
//! Keep the argument names identical to `src/api.ts`: they are the wire names.

use crate::agents::cli;
use crate::agents::cloud;
use crate::agents::mbus::AgentBusMessageView;
use crate::agents::AgentMention;
use crate::agents::AgentOrchestration;
use crate::agents::KeyValue;
use crate::agents::MissionStateView;
use crate::agents::SubAgent;
use crate::AppState;
use tauri::{Manager, State};

#[tauri::command]
pub(crate) fn list_sub_agents(state: State<'_, AppState>) -> Vec<SubAgent> {
    crate::agents::list_sub_agents(state)
}

#[tauri::command]
pub(crate) fn list_agent_mentions(state: State<'_, AppState>) -> Vec<AgentMention> {
    crate::agents::list_agent_mentions(state)
}

#[tauri::command]
pub(crate) fn refresh_agent_index(state: State<'_, AppState>) -> Result<Vec<SubAgent>, String> {
    crate::agents::refresh_agent_index(state)
}

#[tauri::command]
pub(crate) fn save_sub_agent(
    state: State<'_, AppState>,
    agent: SubAgent,
) -> Result<SubAgent, String> {
    crate::agents::save_sub_agent(state, agent)
}

#[tauri::command]
pub(crate) fn delete_sub_agent(state: State<'_, AppState>, id: String) -> Result<(), String> {
    crate::agents::delete_sub_agent(state, id)
}

#[tauri::command]
pub(crate) fn get_agent_orchestration(state: State<'_, AppState>) -> AgentOrchestration {
    crate::agents::get_agent_orchestration(state)
}

#[tauri::command]
pub(crate) fn save_agent_orchestration(
    state: State<'_, AppState>,
    orchestration: AgentOrchestration,
) -> Result<(), String> {
    crate::agents::save_agent_orchestration(state, orchestration)
}

#[tauri::command]
pub(crate) async fn probe_agent_cli(
    command: String,
    args: Option<Vec<String>>,
) -> Result<cli::CliProbe, String> {
    crate::agents::probe_agent_cli(command, args).await
}

#[tauri::command]
pub(crate) async fn probe_agent_cloud(
    endpoint: String,
    token: Option<String>,
    headers: Option<Vec<KeyValue>>,
) -> Result<cloud::CloudProbe, String> {
    crate::agents::probe_agent_cloud(endpoint, token, headers).await
}

#[tauri::command]
pub(crate) async fn list_agent_missions(
    session_id: String,
    app: tauri::AppHandle,
) -> Result<Vec<MissionStateView>, String> {
    crate::ipc::off_ui::db(&app, move |_, state| {
        crate::agents::list_agent_missions(state, session_id)
    })
    .await
}

#[tauri::command]
pub(crate) async fn list_mission_bus_messages(
    mission_id: String,
    limit: Option<usize>,
    app: tauri::AppHandle,
) -> Result<Vec<AgentBusMessageView>, String> {
    crate::ipc::off_ui::db(&app, move |_, state| {
        crate::agents::mbus::list_mission_bus_messages(state, mission_id, limit)
    })
    .await
}

/// One sub-agent's durable thread (PATCH v2.23): summary + newest messages.
/// Read-only; a thread is created by the first task dispatched to the agent.
#[tauri::command]
pub(crate) async fn get_agent_thread(
    agent_id: String,
    limit: Option<usize>,
    app: tauri::AppHandle,
) -> Result<crate::agents::thread::ThreadView, String> {
    crate::ipc::off_ui::db(&app, move |_, state| {
        let db = state
            .db
            .lock()
            .map_err(|err| format!("lock database for agent thread: {err}"))?;
        crate::agents::thread::load_thread_view(&db, &agent_id, limit.unwrap_or(200))
    })
    .await
}

/// Private chat to one sub-agent (PATCH v2.24): the message becomes a `chat`
/// row of the agent's thread and a chat turn runs on that thread context —
/// detached, so the composer returns at once and the room / thread block pick
/// the reply up on their next refresh. Only `llm` agents hold a thread.
#[tauri::command]
pub(crate) async fn send_agent_chat(
    agent_id: String,
    text: String,
    session_id: Option<String>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    let body = text.trim().to_string();
    if body.is_empty() {
        return Err("message cannot be empty".to_string());
    }
    let state = app.state::<AppState>();
    let agent = crate::agents::load_configured_agents(&state.agents_config_path)
        .agents
        .into_iter()
        .find(|agent| agent.id == agent_id)
        .ok_or_else(|| format!("unknown sub-agent '{agent_id}'"))?;
    if agent.agent_type != crate::agents::AGENT_TYPE_LLM {
        return Err(format!(
            "'{}' is a {} agent: only `llm` sub-agents hold a thread and can chat.",
            agent.name, agent.agent_type
        ));
    }
    let session = session_id.unwrap_or_else(|| "agent-chat".to_string());
    let config = state
        .config
        .lock()
        .map_err(|err| format!("lock config for agent chat: {err}"))?
        .clone();
    let workspace_dir = state
        .workspace_dir
        .lock()
        .map_err(|err| format!("lock workspace dir for agent chat: {err}"))?
        .clone();
    let client = crate::http::build_http_client()?;
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    tauri::async_runtime::spawn(async move {
        crate::agents::thread::run_agent_chat_turn(
            &app,
            &client,
            &config,
            &session,
            &agent,
            workspace_dir,
            &body,
            &cancel,
        )
        .await;
    });
    Ok(())
}

/// The meeting room's group post (PATCH v2.24): the user writes to a live
/// topic as the synthetic `user` sender. Peers subscribed to the topic and
/// able to receive now get it in their next inbox drain; the bus error (for
/// example "no peer is currently subscribed") is returned to the composer
/// as-is.
#[tauri::command]
pub(crate) async fn publish_room_message(
    bus_id: String,
    topic: String,
    body: String,
    app: tauri::AppHandle,
) -> Result<(), String> {
    let bus = crate::agents::mbus::live_bus(&bus_id).ok_or_else(|| {
        "this meeting room's bus is no longer live — the run has settled and nobody is listening"
            .to_string()
    })?;
    crate::agents::mbus::publish_from_user_and_record(&app, &bus, &topic, &body)?;
    Ok(())
}
