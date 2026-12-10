import {
  invoke,
} from "@tauri-apps/api/core";
import {
  listen,
  UnlistenFn,
} from "@tauri-apps/api/event";
import type {
  EvolutionMemoryEntry,
  EvolutionMaintenanceState,
} from "../types";

/**
 * Ranked evolution memory entries, in exactly the order the prompt injects
 * them. Read-only: the panel never mutates memory.
 */
export async function listEvolutionMemory(): Promise<EvolutionMemoryEntry[]> {
  return invoke("list_evolution_memory");
}

/** Full markdown of one entry (front matter + body), hot or archived. */
export async function readEvolutionEntry(key: string): Promise<string> {
  return invoke("read_evolution_entry", { key });
}

/**
 * Start a silent maintenance pass. Returns as soon as the backend claimed the
 * run; the outcome arrives through `onEvolutionMaintenanceState`.
 */
export async function startEvolutionMaintenance(
  modelOverride?: string,
): Promise<void> {
  return invoke("start_evolution_maintenance", { modelOverride });
}

/** Stop the running maintenance pass (double-click on the napping face). */
export async function stopEvolutionMaintenance(): Promise<void> {
  return invoke("stop_evolution_maintenance");
}

/** Whether a maintenance pass is running (used to restore the napping face). */
export async function getEvolutionMaintenanceState(): Promise<boolean> {
  return invoke("get_evolution_maintenance_state");
}

/** Subscribe to the maintenance turn's start / terminal state. */
export async function onEvolutionMaintenanceState(
  cb: (state: EvolutionMaintenanceState) => void,
): Promise<UnlistenFn> {
  return listen<EvolutionMaintenanceState>("evolution-maintenance-state", (e) =>
    cb(e.payload),
  );
}

// ─── Launch (the boot veil) ──────────────────────────────────────────────────
