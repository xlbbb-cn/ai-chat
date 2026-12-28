/**
 * Plan mode (a per-conversation, read-only planning mode) — the plan file the
 * `plan` tool writes and the review overlay reads back.
 */

/** The conversation's plan file, as `get_plan` returns it. */
export interface PlanView {
  /** Workspace-relative path (`.data/plans/<session_id>.md`). */
  path: string;
  content: string;
  /** 1 + the number of `.bak.<n>` backups — the "第 N 版" the strip shows. */
  revision: number;
  lines: number;
  /** File mtime in epoch milliseconds. */
  updated_at_ms: number;
}

/** Outcome of `plan_save_edit`. */
export interface PlanEditOutcome {
  /** `false` when the submitted text equalled the disk copy (nothing written). */
  changed: boolean;
  path: string;
  revision: number;
  lines: number;
  /** Unified diff (before → after) to send back to the model; null when unchanged. */
  diff: string | null;
  /** True when `diff` was cut at the configured cap. */
  diff_truncated: boolean;
}

/** Payload of the backend `plan-updated` event. */
export interface PlanUpdated {
  session_id: string;
  path: string;
  revision: number;
  lines: number;
  updated_at_ms: number;
}
