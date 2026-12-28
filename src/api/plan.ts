import { invoke } from "@tauri-apps/api/core";
import type { PlanEditOutcome, PlanView } from "../types";

/**
 * Plan mode (src-tauri/src/plan.rs): the per-conversation switch and the plan
 * file the `plan` tool writes. The overlay's save returns the unified diff
 * the frontend sends back to the model as the next user message.
 */

/** Whether this conversation runs in plan mode (read-only planning). */
export async function getSessionPlanMode(sessionId: string): Promise<boolean> {
  return invoke("get_session_plan_mode", { sessionId });
}

/** Turn plan mode on or off for this conversation. Returns the stored value. */
export async function setSessionPlanMode(
  sessionId: string,
  enabled: boolean,
): Promise<boolean> {
  return invoke("set_session_plan_mode", { sessionId, enabled });
}

/** The conversation's plan file, or null when it has none yet. */
export async function getPlan(sessionId: string): Promise<PlanView | null> {
  return invoke("get_plan", { sessionId });
}

/** Save the overlay's edit; returns the diff to feed back to the model. */
export async function planSaveEdit(
  sessionId: string,
  content: string,
): Promise<PlanEditOutcome> {
  return invoke("plan_save_edit", { sessionId, content });
}
