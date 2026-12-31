import {
  invoke,
} from "@tauri-apps/api/core";
import type {
  SubAgent,
  AgentMention,
  AgentOrchestration,
  AgentMissionSnapshot,
  AgentBusMessage,
  AgentThreadView,
  CliProbe,
  CloudProbe,
  KeyValue,
} from "../types";

export async function listSubAgents(): Promise<SubAgent[]> {
  return invoke("list_sub_agents");
}

/**
 * Re-scan the agents/ markdown tree, replace `agents/index.yaml`, and return
 * the merged roster. The Sub Agents panel's Refresh button is the only
 * discovery trigger.
 */
export async function refreshSubAgentIndex(): Promise<SubAgent[]> {
  return invoke("refresh_agent_index");
}

/**
 * Lightweight `+agent` popup roster: enabled `llm` agents with a system prompt,
 * already carrying the token that gets inserted after `+`.
 */
export async function listAgentMentions(): Promise<AgentMention[]> {
  return invoke("list_agent_mentions");
}

export async function saveSubAgent(agent: SubAgent): Promise<SubAgent> {
  return invoke("save_sub_agent", { agent });
}

export async function deleteSubAgent(id: string): Promise<void> {
  return invoke("delete_sub_agent", { id });
}

export async function getAgentOrchestration(): Promise<AgentOrchestration> {
  return invoke("get_agent_orchestration");
}

export async function saveAgentOrchestration(
  orchestration: AgentOrchestration,
): Promise<void> {
  return invoke("save_agent_orchestration", { orchestration });
}

export async function listAgentMissions(
  sessionId: string,
): Promise<AgentMissionSnapshot[]> {
  return invoke("list_agent_missions", { sessionId });
}

export async function listMissionBusMessages(
  missionId: string,
  limit = 200,
): Promise<AgentBusMessage[]> {
  return invoke("list_mission_bus_messages", { missionId, limit });
}

/**
 * One agent's durable thread (PATCH v2.23): the summary and the newest rows of
 * `agent_thread_messages`, oldest first. Creates nothing — a thread exists
 * once the agent ran a task.
 */
export async function getAgentThread(
  agentId: string,
  limit = 200,
): Promise<AgentThreadView> {
  return invoke("get_agent_thread", { agentId, limit });
}

/** The mbus route id of one sub-agent's thread (`agent-mbus-route`). */
export function threadRoute(agentId: string): string {
  return `thread:${agentId}`;
}

/**
 * Private chat to one sub-agent (PATCH v2.24): the message becomes a `chat`
 * row of the agent's thread and a chat turn runs on that thread context. The
 * call returns as soon as the turn is queued; the reply streams on the
 * agent's mbus route (`agent-mbus-route`, PATCH v2.26) and its rows land in
 * the thread. Only `llm` agents hold a thread.
 */
export async function sendAgentChat(
  agentId: string,
  text: string,
  sessionId?: string | null,
): Promise<void> {
  return invoke("send_agent_chat", {
    agentId,
    text,
    sessionId: sessionId ?? null,
  });
}

/**
 * The meeting room's group post (PATCH v2.24): the user writes to a live
 * mbus topic as the synthetic `user` sender. Rejects with the bus error when
 * nobody subscribed to that topic can receive right now.
 */
export async function publishRoomMessage(
  busId: string,
  topic: string,
  body: string,
): Promise<void> {
  return invoke("publish_room_message", { busId, topic, body });
}

// ─── Agent probes (Sub Agents panel "Test" buttons) ──────────────────────────

/**
 * Resolve a `cli` agent's command (PATH + PATHEXT) and try to run it (`args`,
 * e.g. `["--version"]`).
 */
export async function probeAgentCli(
  command: string,
  args?: string[],
): Promise<CliProbe> {
  return invoke("probe_agent_cli", { command, args: args ?? null });
}

/** Check that a `cloud` agent's endpoint is reachable with the given token. */
export async function probeAgentCloud(
  endpoint: string,
  token?: string,
  headers?: KeyValue[],
): Promise<CloudProbe> {
  return invoke("probe_agent_cloud", {
    endpoint,
    token: token ?? null,
    headers: headers ?? null,
  });
}

// ─── Interaction Log Monitor ──────────────────────────────────────────────────
