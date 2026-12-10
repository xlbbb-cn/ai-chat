/**
 * Phase of the silent maintenance pass, as announced by
 * `evolution-maintenance-state` while `running` is true. The empty state maps
 * it to a short status line instead of showing the idle greeting.
 */
export type EvolutionMaintenancePhase =
  | "inventory"
  | "files"
  | "skills"
  | "memory"
  | "wrap_up";

/**
 * Payload of `evolution-maintenance-state`.
 *
 * The silent maintenance turn (the empty-state "nap face") announces itself
 * here instead of using the `chat-*` stream, so it can never settle a real chat
 * reply. `running: false` always carries an outcome; `error` is present only
 * for `outcome: "error"` and `summary` is the model's final report for `done`.
 * Running events also carry the live phase / round / tool-call count.
 */
export interface EvolutionMaintenanceState {
  running: boolean;
  outcome?: "done" | "stopped" | "error";
  error?: string;
  summary?: string;
  phase?: EvolutionMaintenancePhase;
  round?: number;
  toolCalls?: number;
}

/**
 * Where the launch-time database pass stands — `db::startup_maintenance` in
 * `src-tauri/src/db/logs.rs`, announced by `startup-maintenance` and returned
 * by `get_startup_maintenance_state` (same payload on purpose: the pass starts
 * in `setup`, so a webview that loads mid-pass reads the phase once and then
 * follows the event).
 *
 * `checking` and `compacting` are the two the boot veil has to wait for;
 * `idle`, `done`, `deferred` and `failed` all mean the launch is free to
 * continue.
 */
export type StartupMaintenancePhase =
  | "idle"
  | "checking"
  | "compacting"
  | "deferred"
  | "done"
  | "failed";

export interface StartupMaintenanceState {
  phase: StartupMaintenancePhase;
  /** `chat.db` size before the rewrite, in bytes (`0` until measured). */
  bytes_before: number;
  /** … and after it (`0` until the rewrite finished). */
  bytes_after: number;
}
