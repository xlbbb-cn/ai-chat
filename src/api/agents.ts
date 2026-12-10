import {
  invoke,
} from "@tauri-apps/api/core";
import type {
  SubAgent,
  AgentMention,
  AgentOrchestration,
  AgentMissionSnapshot,
  AgentBusMessage,
  DeliverableBatch,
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

/**
 * Deliverable files produced in this chat session
 * (`.data/deliver/<session-id>/<batch>/…`), newest batch first.
 */
export async function listDeliverables(
  sessionId: string,
): Promise<DeliverableBatch[]> {
  return invoke("list_deliverables", { sessionId });
}

export async function listMissionBusMessages(
  missionId: string,
  limit = 200,
): Promise<AgentBusMessage[]> {
  return invoke("list_mission_bus_messages", { missionId, limit });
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
