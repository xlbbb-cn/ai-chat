import type {
  KeyValue,
} from "./config";

export interface SubAgent {
  id: string;
  name: string;
  description: string;
  /** Execution backend; the other type's settings are ignored. */
  agent_type: AgentType;
  // ── `llm` backend ──
  system_prompt: string;
  model?: string;
  max_tokens?: number;
  max_complete_tokens?: number;
  temperature?: number;
  allowed_tools: string[];
  allowed_skills: string[];
  max_iterations: number;
  /**
   * `llm` only: inject the tools of every enabled MCP server. The task owns
   * its own MCP server processes and stops them when it ends.
   */
  enable_mcp?: boolean;
  // ── `llm` file-backed definition ──
  /** Display emoji from the md frontmatter (content, not a UI icon). */
  emoji?: string;
  /** Author color from the md frontmatter; stored, never painted as a UI accent. */
  color?: string;
  /** Relative path under `<app_data>/agents` holding the definition. */
  file?: string;
  /** Frontmatter parse error for a discovered file. */
  parse_error?: string;
  /** Whether `sub_agents.json` already has a config entry for this agent. */
  configured?: boolean;
  // ── `cli` backend ──
  cli: CliAgentSettings;
  // ── `cloud` backend ──
  cloud: CloudAgentSettings;
  /**
   * `cli` / `cloud` agents only: ask the user before this agent's first run in
   * each app session. Off = the enabled switch is the standing authorization.
   */
  require_approval: boolean;
  enabled: boolean;
}

/**
 * One row of the composer's `+agent` popup: an enabled `llm` sub-agent whose
 * system prompt can be embedded into a new session. The prompt itself is not
 * part of this payload — the backend snapshots it when the session starts.
 */
/**
 * One `+agent` role frozen into a conversation by its first send
 * (`session_meta.embedded_roles`). A snapshot, not a live reference — renaming
 * or deleting the agent never changes a conversation that already started.
 */
export interface EmbeddedRole {
  id: string;
  name: string;
  description: string;
  /**
   * The `+token` the composer inserted for this role. The transcript hides that
   * token in the user bubble, so the snapshot has to carry the spelling the
   * user typed. Empty for a conversation snapshotted before the field existed.
   */
  token: string;
  prompt: string;
}

export interface AgentMention {
  id: string;
  name: string;
  description: string;
  emoji?: string;
  /** The token inserted after `+` in the composer. */
  token: string;
}

export interface AgentOrchestration {
  /** Sub-agent system: advertises and allows `call_subagent`. */
  use_agents: boolean;
  /**
   * Automatic planning pass (agent selection + task plan) before every answer.
   * Off keeps `call_subagent`, so the main agent delegates manually.
   */
  auto_plan: boolean;
  auto_configure: boolean;
  /**
   * Model the planner runs on: the agent selection, the task plan and the mbus
   * supervisor. Missing / `null` follows the main chat model; sub-agents keep
   * their own `model`.
   */
  planner_model?: string | null;
  max_concurrent: number;
  /**
   * How many instances of one agent may run at once — planner-dispatched
   * mission tasks and parallel `call_subagent` calls share the limit.
   * `0` = no per-agent cap (the same agent may run several instances).
   */
  max_per_agent: number;
  mode: "parallel" | "sequential";
  /** Mission message bus + planner supervision (default true). */
  mbus_enabled: boolean;
  /**
   * Max mbus messages between any two sub-agents, both directions combined.
   * Reaching it blocks the pair and asks the planner to mediate. `0` disables
   * the per-pair cap.
   */
  mbus_pair_limit: number;
}

/**
 * How a sub-agent is executed:
 * - `llm`   — the built-in autonomous LLM loop (tools + mission state);
 * - `cli`   — a headless coding CLI installed on this machine;
 * - `cloud` — a remote HTTP agent endpoint.
 */
export type AgentType = "llm" | "cli" | "cloud";

/**
 * Settings of a `cli` agent. `command` + `args` form the argv template:
 * `{prompt}`, `{model}`, `{cwd}` and `{agent_name}` are substituted before
 * spawning. With `prompt_via: "stdin"` the prompt is piped to the child.
 */
export interface CliAgentSettings {
  command: string;
  args: string[];
  prompt_via: "arg" | "stdin" | string;
  model_args: string[];
  env: KeyValue[];
  /** Run timeout in seconds; 0 = no timeout. */
  default_timeout_seconds: number;
}

/**
 * Settings of a `cloud` agent: an HTTP endpoint that accepts the task and
 * returns the result, optionally asynchronously through `poll_url`.
 */
export interface CloudAgentSettings {
  endpoint: string;
  token: string;
  headers: KeyValue[];
  /** JSON body template. `{prompt}` / `{agent_name}` / `{cwd}` are escaped; `{image_b64}` / `{image_data_url}` / `{images_data_urls}` (a full JSON array value) inject the task's input images; any other `{key}` comes from the delegating call's `params`. */
  body_template: string;
  /** Dot path into the response holding the text (e.g. `choices.0.message.content`). */
  result_path: string;
  /** Overall timeout in seconds covering polling; 0 = no timeout. */
  timeout_seconds: number;
  /** Per-request HTTP timeout in seconds; 0 = the built-in 600 s. */
  request_timeout_seconds?: number;
  /** Seconds to wait before the first poll (video APIs spend their first ~20-30 s queueing). */
  poll_first_delay_seconds?: number;
  /** Status-query HTTP method: "get" (default) or "post". */
  poll_method?: string;
  /** Async mode: poll this URL (`{id}` placeholder). Empty = single response. */
  poll_url: string;
  poll_id_path: string;
  poll_status_path: string;
  poll_done_values: string[];
  poll_failed_values: string[];
  poll_interval_seconds: number;
}

/** Result of `probe_agent_cli`: the resolved executable and its output. */
export interface CliProbe {
  command: string;
  resolved_path: string;
  exit_code?: number | null;
  output: string;
}

/** Result of `probe_agent_cloud`: endpoint reachability. */
export interface CloudProbe {
  endpoint: string;
  reachable: boolean;
  status?: number | null;
  detail: string;
}

/** `agent-task-token` payload: one streamed chunk of agent output. */
export interface AgentTaskTokenEvent {
  task_id: string;
  /** Chat session the task belongs to; the listener drops other sessions. */
  session_id?: string | null;
  token: string;
}

/**
 * `agent-task-tool` payload: one tool call on a sub-agent task row.
 *
 * `phase: "progress"` carries only `text` (a one-line progress note emitted by
 * the tool itself); `"start"` / `"done"` bracket the actual call. The row's
 * status is never derived from this event — it only feeds the activity line.
 */
export interface AgentTaskToolEvent {
  task_id: string;
  /** Chat session the task belongs to; the listener drops other sessions. */
  session_id?: string | null;
  phase: "start" | "progress" | "done";
  tool?: string;
  detail?: string;
  text?: string;
  duration_ms?: number;
  ok?: boolean;
}

/** `agent-task-reasoning` payload: one streamed reasoning delta. */
export interface AgentTaskReasoningEvent {
  task_id: string;
  /** Chat session the task belongs to; the listener drops other sessions. */
  session_id?: string | null;
  token: string;
}

export interface AgentTaskEvent {
  task_id: string;
  /** Chat session the task belongs to; the listener drops other sessions. */
  session_id?: string | null;
  agent_id: string;
  agent_name: string;
  description?: string;
  summary?: string;
  error?: string;
  /** Terminal outcome of a task (`agent-task-done`). */
  status?: "success" | "stopped" | "error";
  /** Why a planned task never ran (unknown agent, unmet dependency, stop). */
  reason?: string;
  /**
   * Workspace-relative directory the task was told to work in. `null` (or
   * absent) means the workspace root.
   */
  cwd?: string | null;
}

/** One live `agent-mbus-message` event (planner or sub-agent publish). */
export interface AgentMbusMessageEvent {
  bus_id: string;
  session_id: string;
  from_id: string;
  from_name: string;
  target_kind: "direct" | "topic";
  /** Task id for direct, topic name for topic. */
  target_id: string;
  topic: string;
  body: string;
  recipients: Array<{ id: string; name: string }>;
  created_at_ms: number;
}

/** `agent-planner-state`: live supervision status for the planner row. */
export interface AgentPlannerStateEvent {
  session_id: string;
  bus_id: string;
  task_id: string;
  status: "thinking" | "monitoring" | "done" | "stopped" | "error";
  activation: number;
  task_count: number;
  activity: string;
}

/** `agent-planner-action`: one planner decision mirrored into the tool group. */
export interface AgentPlannerActionEvent {
  session_id: string;
  bus_id: string;
  task_id: string;
  action_id: string;
  activation: number;
  round: number;
  /** schedule | send | status | history | subscribe | unsubscribe | finish */
  action: string;
  status: "running" | "done" | "error";
  target: string;
  detail: string;
  created_at_ms: number;
}

/** Persisted mission-bus message rendered in the Agent Mission panel. */
export interface AgentBusMessage {
  id: number;
  bus_id: string;
  from_id: string;
  from_name: string;
  target_kind: "direct" | "topic";
  target_id: string;
  to_name: string;
  topic: string;
  body: string;
  recipient_count: number;
  created_at: string;
}

/**
 * Selector decision for one turn (`agent-selection` event). `delegate: false`
 * means the request is answered without sub-agents.
 */
export interface AgentSelectionEvent {
  /** Chat session the decision belongs to; the listener drops other sessions. */
  session_id?: string | null;
  delegate: boolean;
  confidence: number;
  agents: Array<{ id: string; name: string; role: string; why: string }>;
}

export interface AgentMissionTask {
  task_id: string;
  name: string;
  description: string;
  status: "pending" | "in_progress" | "completed" | string;
}

export interface AgentMissionSnapshot {
  mission_id: string;
  session_id: string;
  agent_id: string;
  agent_name: string;
  /** Mission bus of the orchestration batch; null for direct call_subagent runs. */
  bus_id?: string | null;
  root_task_description: string;
  root_task_context: string;
  status: string;
  mission_accomplished: boolean;
  episodic_summary: string;
  final_report: string;
  /** Legacy `ask_main_agent` log. The tool is gone, so new missions leave it empty. */
  help_notes?: string;
  active_tasks: AgentMissionTask[];
  active_task_count: number;
  created_at: string;
  updated_at: string;
}

/** One persisted message of a sub-agent thread (`get_agent_thread`). */
export interface AgentThreadMessage {
  id: number;
  role: "system" | "user" | "assistant" | "tool" | string;
  /** `chat` user message · `task` dispatched brief · `run` execution · `final` hand-off · `mbus` peer message */
  kind: "chat" | "task" | "run" | "final" | "mbus" | string;
  /** The OpenAI message object exactly as it went to the model. */
  message: {
    role?: string;
    content?: string | null | Array<{ type?: string; text?: string }>;
    tool_calls?: Array<{
      id?: string;
      type?: string;
      function?: { name?: string; arguments?: string };
    }>;
    tool_call_id?: string;
    reasoning_content?: string;
    [key: string]: unknown;
  };
  meta: string;
  created_at: string;
}

/** The thread's compressed past: the summary and the id it covers up to. */
export interface AgentThreadSummary {
  summary: string;
  covered_until_id: number;
  boundary_text: string;
  updated_at: string;
}

/** `get_agent_thread`: one agent's durable thread (PATCH v2.23). */
export interface AgentThreadView {
  agent_id: string;
  agent_name: string;
  summary: AgentThreadSummary | null;
  /** Newest messages, oldest first (a window of the whole thread). */
  messages: AgentThreadMessage[];
  /** Rows in the whole thread. */
  total: number;
}

/**
 * `agent-mbus-route` (PATCH v2.26): one ephemeral event on an mbus route —
 * stream deltas, thread rows, turn boundaries, rewinds. The route
 * `thread:<agent_id>` carries one sub-agent's live output; nothing here is
 * persisted (the thread rows are), counted or delivered to a peer's inbox.
 */
export interface AgentMbusRouteEvent {
  session_id: string;
  /** `thread:<agent_id>` — see `threadRoute()` in `api/agents.ts`. */
  route: string;
  agent_id: string;
  kind: "token" | "reasoning" | "row" | "turn-start" | "turn-end" | "rewind";
  token?: string;
  /** A `get_agent_thread` row, for `kind === "row"`. */
  row?: AgentThreadMessage;
  error?: string;
}

