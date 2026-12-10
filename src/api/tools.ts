import {
  invoke,
} from "@tauri-apps/api/core";
import type {
  ServeProcessInfo,
  SleepLockState,
  TimerEntry,
  BackgroundTaskState,
  TodoListSummary,
  TodoAskAnswer,
  TodoAskRequest,
  ConfirmRequest,
} from "../types";

/**
 * Pending delay timers (soonest first). Used once on mount; afterwards the
 * `timer-state` event keeps the list current.
 */
export async function listTimers(): Promise<TimerEntry[]> {
  return invoke("list_timers");
}

/** Cancel a pending timer so it never resumes the conversation. */
export async function cancelTimer(id: string): Promise<TimerEntry> {
  return invoke("cancel_timer", { id });
}

// ─── Background tool tasks ───────────────────────────────────────────────────

/** Background tasks of one chat session (used on mount / session switch). */
export async function listBackgroundTasks(
  sessionId: string,
): Promise<BackgroundTaskState[]> {
  return invoke("list_background_tasks", { sessionId });
}

// ─── Todo list ───────────────────────────────────────────────────────────────

/** Stop one background task; its whole process tree is terminated. */
export async function cancelBackgroundTask(
  taskId: string,
): Promise<BackgroundTaskState> {
  return invoke("cancel_background_task", { taskId });
}

/**
 * Current sleep-lock state (badge in the timer bar). Used once on mount;
 * afterwards the `sleep-lock` event reports every change.
 */
export async function getSleepLockState(): Promise<SleepLockState> {
  return invoke("get_sleep_lock_state");
}

// ─── run_shell serve processes ───────────────────────────────────────────────

/**
 * The session's active todo list, or `null` when it has none. The panel is
 * mounted per assistant message and therefore has no state of its own: this is
 * what makes a list created in an earlier turn (or before a reload) visible as
 * soon as the user sends the next message.
 */
export async function getActiveTodoList(
  sessionId: string,
): Promise<TodoListSummary | null> {
  return invoke("get_active_todo_list", { sessionId });
}

/**
 * Submit (or dismiss) a pending `todos ask` form. `answers` carries one
 * `{ id, value }` pair per question; `null` dismisses the form and the tool
 * tells the model the user skipped it. The backend ignores a stale request id,
 * so a late panel cannot answer a newer form.
 */
export async function todoAskReply(
  requestId: string,
  answers: TodoAskAnswer[] | null,
): Promise<void> {
  return invoke("todo_ask_reply", { requestId, answers });
}

/**
 * The still-open `todos ask` form, if any — called on mount so a webview
 * reload restores the panel instead of leaving the assistant waiting on a
 * form nobody can see. `sessionId` narrows it to one conversation; without it
 * the call answers whatever form is open (what a plugin asking meant before
 * the gates became per-conversation).
 */
export async function getPendingTodoAsk(
  sessionId?: string,
): Promise<TodoAskRequest | null> {
  return invoke("get_pending_todo_ask", { sessionId });
}

/**
 * Every still-open `todos ask` form, one per conversation — what a reloading
 * window restores so a background conversation's form still badges its History
 * row while the user reads another chat.
 */
export async function getPendingTodoAsks(): Promise<TodoAskRequest[]> {
  return invoke("get_pending_todo_asks");
}

/**
 * The still-open approval request, if any — same reason as
 * `getPendingTodoAsk`: a webview reload must land back on the gate that is
 * blocking the turn instead of waiting out the gate's ceiling.
 */
export async function getPendingConfirm(
  sessionId?: string,
): Promise<ConfirmRequest | null> {
  return invoke("get_pending_confirm", { sessionId });
}

/** Every still-open approval, one per conversation (see `getPendingTodoAsks`). */
export async function getPendingConfirms(): Promise<ConfirmRequest[]> {
  return invoke("get_pending_confirms");
}

/**
 * Every background process started by `run_shell` with `run_type: "serve"`,
 * including recently finished ones. Polled by the Tools panel monitor.
 */
export async function listServeProcesses(): Promise<ServeProcessInfo[]> {
  return invoke("list_serve_processes");
}

/** Stop one serve process (or remove a finished entry). */
export async function stopServeProcess(serveId: string): Promise<string> {
  return invoke("stop_serve_process", { serveId });
}
