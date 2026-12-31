import { invoke } from "@tauri-apps/api/core";
import type { ResearchView } from "../types";

/**
 * Research mode (src-tauri/src/research.rs): the per-conversation switch and
 * the report file the `research` tool writes. The report overlay reads the
 * file back through `getResearch`.
 */

/** Whether this conversation runs in research mode (research skill + report). */
export async function getSessionResearchMode(sessionId: string): Promise<boolean> {
  return invoke("get_session_research_mode", { sessionId });
}

/** Turn research mode on or off for this conversation. Returns the stored value. */
export async function setSessionResearchMode(
  sessionId: string,
  enabled: boolean,
): Promise<boolean> {
  return invoke("set_session_research_mode", { sessionId, enabled });
}

/** The conversation's research report file, or null when it has none yet. */
export async function getResearch(sessionId: string): Promise<ResearchView | null> {
  return invoke("get_research", { sessionId });
}
