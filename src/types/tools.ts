/**
 * One background tool task, mirrored from the Rust `BackgroundTaskSnapshot`
 * (`background-task-state` events, `list_background_tasks` command).
 */
export interface BackgroundTaskState {
  id: string;
  session_id: string;
  tool: string;
  label: string;
  status: "running" | "done" | "failed" | "cancelled";
  started_at_ms: number;
  elapsed_ms: number;
  preview?: string;
}

/**
 * A pending delay timer created by the assistant through the `timer_set` tool.
 *
 * When it fires, the backend emits `timer-fired` and the frontend injects
 * `message` into the chat session identified by `session_id` as a new user turn,
 * so the assistant resumes the task. Mirrors the Rust `TimerEntry` in
 * `src-tauri/src/timer.rs`.
 */
export interface TimerEntry {
  id: string;
  session_id: string;
  /** Short human-readable label for the timer bar, e.g. "collect logs". */
  label: string;
  /** Instruction injected into the chat when the timer fires. */
  message: string;
  /** Creation time, milliseconds since the UNIX epoch. */
  created_at: number;
  /** Fire time, milliseconds since the UNIX epoch. */
  fire_at: number;
}

/**
 * Cross-platform "system awake" lock state. Mirrors `SleepLockState` in
 * `src-tauri/src/tools/timer.rs`: held while a timer is pending or a chat turn
 * is streaming, which keeps the OS from suspending mid-task.
 */
export interface SleepLockState {
  /** True while the OS has been asked not to idle-suspend. */
  active: boolean;
  /** Number of live holders (pending timers, running turns, …). */
  holders: number;
}

/**
 * One background process started by `run_shell` with `run_type: "serve"`.
 * Mirrors `ServeProcessInfo` in `src-tauri/src/tools/serve.rs`; the Tools panel
 * polls it to monitor running serve processes and stop them.
 */
export interface ServeProcessInfo {
  id: string;
  pid: number;
  /** Shell the script runs in (`bash`, `sh`, `powershell`, `pwsh`). */
  shell_type: string;
  /** Script preview, clamped by the backend. */
  code: string;
  cwd: string;
  /**
   * The chat session whose turn spawned this process. The transcript's
   * background panel renders only its own conversation's servers; the snapshot
   * itself is global (several callers want the whole list).
   */
  session_id: string;
  /** `running`, `exited`, `lost`, `stopped` or `unknown`. */
  state: string;
  exit_code: number | null;
  /** Seconds since the process was started. */
  uptime_secs: number;
  /** Tail of stdout/stderr (last few lines). */
  recent_output: string;
}

/** One item of a session's todo list (`todos` tool / `<workspace>/.data/todos`). */
export interface TodoRecord {
  id: string;
  session_id: string;
  list_id: string;
  /** Parent item id when this is a subtask (`todos` add `parent_id`). */
  parent_id?: string | null;
  title: string;
  description: string;
  status: string;
  position: number;
  created_at: string;
  updated_at: string;
  completed_at: string | null;
}

/** A whole todo list plus its derived counters, as stored on disk. */
export interface TodoListSummary {
  list_id: string;
  session_id: string;
  title: string;
  description: string;
  total: number;
  pending: number;
  in_progress: number;
  completed: number;
  cancelled: number;
  created_at: string;
  updated_at: string;
  todos: TodoRecord[];
}

/** Payload of the `todo-state` Tauri event. */
export interface TodoStateEvent {
  type: "todo_state" | "todo_updated" | "todo_cleared" | "todo_list_changed";
  list_id?: string;
  session_id?: string;
  summary?: TodoListSummary;
  todo?: TodoRecord;
}

/** One question of a `todos ask` form, normalized by the backend. */
export interface TodoAskQuestion {
  id: string;
  title: string;
  description?: string;
  /** Selectable answers; absent = free-text question. */
  options?: string[];
  /** A manual input is offered beside (or instead of) the options. */
  allow_custom: boolean;
}

/** Payload of the `todo-ask` Tauri event (and of `get_pending_todo_ask`). */
export interface TodoAskRequest {
  request_id: string;
  session_id?: string;
  call_id?: string;
  topic?: string;
  questions: TodoAskQuestion[];
}

/** One submitted answer, addressed by question id. */
export interface TodoAskAnswer {
  id: string;
  value: string;
}
