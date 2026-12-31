import { useMemo, useState, useEffect } from "react";
import {
  listSubAgents, saveSubAgent, deleteSubAgent, listAgentMentions,
  getAgentOrchestration, saveAgentOrchestration,
  probeAgentCli, probeAgentCloud, openAgentsDir, refreshSubAgentIndex,
  getConfig, setModelContextLength, getAgentThread,
} from "../api";
import type {
  AgentMention,
  AgentMbusRouteEvent,
  AgentThreadView,
  AgentType,
  AgentTranscriptTask,
  CliAgentSettings,
  CloudAgentSettings,
  KeyValue,
  SubAgent,
  AgentOrchestration,
} from "../types";
import { useI18n, type MessageKey } from "../i18n";
import { listen } from "../api/events";
import {
  FontAwesomeIcon,
  faAnglesLeft,
  faCheck,
  faChevronDown,
  faChevronUp,
  faCommentDots,
  faFolderOpen,
  faGear,
  faListCheck,
  faPen,
  faRotateRight,
  faTriangleExclamation,
  faXmark,
} from "../icons";
import { PromptEditorModal } from "./PromptEditorModal";
import { Portal } from "./Portal";
import { Dropdown } from "./Dropdown";
import { AgentMissionPanel } from "./AgentMissionPanel";
import { AgentRoomPanel } from "./AgentRoomPanel";
import { AgentThreadLog } from "./AgentThreadLog";
import { ImportPage } from "./ImportPage";
import "./AgentsPanel.css";

interface ToolOption {
  id: string;
  /** Tool id as sent to the model — technical, never translated. */
  label: string;
  hintKey: MessageKey;
}

/**
 * Tools an `llm` sub-agent may be granted. A sub-agent thread is isolated
 * (PATCH v2.23): there is no shared `memory` any more — the backend filters it
 * out of any config that still lists it, so it is not offered here either.
 * `todos` stays with the main agent (the backend still understands that id for
 * backwards compatibility, but it is not offered here).
 */
const KNOWN_TOOLS: ToolOption[] = [
  {
    id: "file_actions",
    label: "file_actions",
    hintKey: "agents.toolHints.fileActions",
  },
  {
    id: "run_shell",
    label: "run_shell",
    hintKey: "agents.toolHints.runShell",
  },
];

const AGENT_TYPES: AgentType[] = ["llm", "cli", "cloud"];

const TYPE_LABEL_KEYS: Record<AgentType, MessageKey> = {
  llm: "agents.typeLlm",
  cli: "agents.typeCli",
  cloud: "agents.typeCloud",
};

interface AgentStatus {
  status: "idle" | "running" | "done" | "error";
  description?: string;
  summary?: string;
  error?: string;
  tokens?: number;
}

interface Props {
  onClose: () => void;
  onAgentsChange: (enabledCount: number) => void;
  useAgentsEnabled: boolean;
  onToggleUseAgents: (enabled: boolean) => void;
  /**
   * Automatic planning, mirrored up to `App` because the turn reads it per
   * request — same contract as `useAgentsEnabled`.
   */
  autoPlanEnabled: boolean;
  onToggleAutoPlan: (enabled: boolean) => void;
  agentStatuses: Record<string, AgentStatus>;
  /**
   * Live conversations keyed by task id. The panel shows the newest task per
   * agent, so a re-run replaces the previous transcript instead of stacking.
   */
  agentTranscripts?: Record<string, AgentTranscriptTask>;

  /**
   * Open a fresh conversation addressed to one sub-agent — the card's "New
   * chat" action. Only agents the composer's `+agent` popup would offer
   * (enabled `llm` agents with a system prompt) get the button, because that
   * roster is what carries the `+token` the new draft is seeded with.
   */
  onChatWithAgent: (mention: AgentMention) => void;

  /**
   * Chat the panel belongs to. The missions monitor is scoped to one session,
   * so the button that opens it lives here — next to "New Agent" — instead of
   * behind Settings, where it needed the chat to be open anyway.
   */
  sessionId?: string | null;
  /**
   * A sub-agent task the transcript card asked to open ("对话"): the panel
   * unfolds its conversation and scrolls it into view. `seq` bumps per click, so
   * clicking the same card twice focuses again.
   */
  focusTask?: { taskId: string; seq: number } | null;
  /**
   * A meeting room the transcript card asked to open ("会议室"): the mission
   * bus of that card. `seq` bumps per click, so the same card re-focuses.
   */
  roomFocus?: { taskId: string; busId: string; seq: number } | null;
}

/** Newest conversation lines rendered per task; the rest stay in state. */
const CONVERSATION_VISIBLE_ENTRIES = 24;

/** Default timeouts kept in sync with the Rust `serde` defaults. */
const DEFAULT_CLI_TIMEOUT_SECONDS = 600;
const DEFAULT_CLOUD_TIMEOUT_SECONDS = 1800;

function emptyCliSettings(): CliAgentSettings {
  return {
    command: "",
    args: [],
    prompt_via: "arg",
    model_args: [],
    env: [],
    default_timeout_seconds: DEFAULT_CLI_TIMEOUT_SECONDS,
  };
}

function emptyCloudSettings(): CloudAgentSettings {
  return {
    endpoint: "",
    token: "",
    headers: [],
    body_template: '{"messages":[{"role":"user","content":"{prompt}"}]}',
    result_path: "choices.0.message.content",
    timeout_seconds: DEFAULT_CLOUD_TIMEOUT_SECONDS,
    request_timeout_seconds: 0,
    poll_first_delay_seconds: 0,
    poll_method: "get",
    poll_url: "",
    poll_id_path: "id",
    poll_status_path: "status",
    poll_done_values: ["completed", "succeeded", "success", "done", "finished"],
    poll_failed_values: ["failed", "error", "cancelled", "canceled"],
    poll_interval_seconds: 5,
  };
}

/** Tools a newly created `llm` agent starts with (matches discovered agents). */
const DEFAULT_LLM_TOOLS = ["file_actions"];

const emptyAgent = (agentType: AgentType = "llm"): SubAgent => ({
  id: "",
  name: "",
  description: "",
  agent_type: agentType,
  system_prompt: "",
  emoji: undefined,
  color: undefined,
  file: undefined,
  model: undefined,
  max_complete_tokens: undefined,
  temperature: undefined,
  allowed_tools: agentType === "llm" ? [...DEFAULT_LLM_TOOLS] : [],
  allowed_skills: [],
  max_iterations: 0,
  enable_mcp: false,
  cli: emptyCliSettings(),
  cloud: emptyCloudSettings(),
  require_approval: true,
  enabled: true,
});

/** Draft wrapper: array fields are edited as one entry per line. */
interface AgentDraft {
  agent: SubAgent;
  /** Type switching is fixed for an existing file-backed `llm` agent. */
  typeLocked: boolean;
  argsText: string;
  modelArgsText: string;
  envText: string;
  headersText: string;
  doneValuesText: string;
  failedValuesText: string;
}

const valuesToLines = (values: string[]): string => values.join("\n");

const linesToValues = (text: string): string[] =>
  text
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line.length > 0);

const pairsToText = (pairs: KeyValue[]): string =>
  pairs.map((pair) => `${pair.key}=${pair.value}`).join("\n");

/**
 * Timeout input: `0` means no timeout; positive values are capped at 7200s.
 * An empty (or not-yet-valid) field falls back to `fallback` instead of `0` —
 * clearing the box must not silently turn the run into "no timeout".
 */
function parseTimeoutSeconds(raw: string, fallback: number): number {
  const trimmed = raw.trim();
  if (trimmed === "") return fallback;
  const value = Number(trimmed);
  if (!Number.isFinite(value)) return fallback;
  return Math.max(0, Math.min(7200, Math.trunc(value)));
}

function textToPairs(text: string): KeyValue[] {
  return text
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line.length > 0)
    .map((line) => {
      const index = line.indexOf("=");
      if (index === -1) return { key: line, value: "" };
      return { key: line.slice(0, index).trim(), value: line.slice(index + 1) };
    });
}

function toDraft(agent: SubAgent): AgentDraft {
  return {
    agent,
    typeLocked: agent.agent_type === "llm" && agent.id.trim().length > 0,
    argsText: valuesToLines(agent.cli.args),
    modelArgsText: valuesToLines(agent.cli.model_args),
    envText: pairsToText(agent.cli.env),
    headersText: pairsToText(agent.cloud.headers),
    doneValuesText: valuesToLines(agent.cloud.poll_done_values),
    failedValuesText: valuesToLines(agent.cloud.poll_failed_values),
  };
}

/** Applies the draft's text fields back onto the agent before saving. */
function draftToAgent(draft: AgentDraft): SubAgent {
  return {
    ...draft.agent,
    cli: {
      ...draft.agent.cli,
      args: linesToValues(draft.argsText),
      model_args: linesToValues(draft.modelArgsText),
      env: textToPairs(draft.envText),
    },
    cloud: {
      ...draft.agent.cloud,
      headers: textToPairs(draft.headersText),
      poll_done_values: linesToValues(draft.doneValuesText),
      poll_failed_values: linesToValues(draft.failedValuesText),
    },
  };
}

/** Normalize an agent's definition path (md files always use forward slashes). */
function agentFile(agent: SubAgent): string {
  return (agent.file ?? "").replace(/\\/g, "/");
}

/**
 * Sidebar grouping: file-backed `llm` agents are grouped by the first folder
 * under `agents/` (`custom/…` for panel-created definitions, `engineering/…`
 * and other imported collections after it). Agents with no definition file —
 * `cli` / `cloud` agents and legacy inline `llm` entries, all created by the
 * user — belong to the `custom` group so they stay above the library.
 * A top-level markdown file has no category and sorts last.
 */
function agentCategory(agent: SubAgent): string {
  const file = agentFile(agent);
  if (!file) return "custom";
  const parts = file.split("/");
  return parts.length > 1 ? parts[0] : "";
}

/**
 * Only `agents/custom/**` files may be deleted from the panel. Library agents
 * (`engineering/…` and other imported collections) are read-only: disabling
 * them removes them from the roster, the original file stays untouched.
 */
function canDeleteAgent(agent: SubAgent): boolean {
  if (agent.agent_type !== "llm") return true;
  const file = agentFile(agent);
  return file === "" || file.startsWith("custom/");
}

interface ProbeState {
  status: "running" | "ok" | "error";
  text: string;
}

/** Sidebar enablement filter. */
type StatusFilter = "all" | "enabled" | "disabled";

const STATUS_FILTERS: StatusFilter[] = ["all", "enabled", "disabled"];

const STATUS_FILTER_LABEL_KEYS: Record<StatusFilter, MessageKey> = {
  all: "agents.filterAll",
  enabled: "agents.filterEnabled",
  disabled: "agents.filterDisabled",
};

export function AgentsPanel({
  onClose,
  onAgentsChange,
  useAgentsEnabled,
  onToggleUseAgents,
  autoPlanEnabled,
  onToggleAutoPlan,
  agentStatuses,
  agentTranscripts,
  onChatWithAgent,
  sessionId,
  focusTask,
  roomFocus,
}: Props) {
  const { t } = useI18n();
  const [agents, setAgents] = useState<SubAgent[]>([]);
  /**
   * The `+agent` roster keyed by agent id: the `+token` each card's "New chat"
   * button seeds, and the proof the agent can be embedded at all (only enabled
   * `llm` agents with a system prompt are on it). Reloaded whenever the roster
   * changes, so enabling or editing an agent flips its button with it.
   */
  const [mentions, setMentions] = useState<Record<string, AgentMention>>({});
  const [orchestration, setOrchestration] = useState<AgentOrchestration>({
    use_agents: false,
    auto_plan: true,
    auto_configure: true,
    planner_model: null,
    max_concurrent: 3,
    max_per_agent: 0,
    mode: "parallel",
    mbus_enabled: true,
    mbus_pair_limit: 4,
  });
  const [draft, setDraft] = useState<AgentDraft | null>(null);
  const [probe, setProbe] = useState<ProbeState | null>(null);
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [isPromptEditorOpen, setIsPromptEditorOpen] = useState(false);
  const [promptDraft, setPromptDraft] = useState("");
  const [search, setSearch] = useState("");
  /** Sidebar filter by enablement: "all" | "enabled" | "disabled". */
  const [statusFilter, setStatusFilter] = useState<StatusFilter>("all");
  /**
   * Advanced orchestration rows are folded by default so the agent list keeps
   * the panel's height; the master row — label, inline "More settings" trigger
   * and the switch itself — stays outside the fold.
   */
  const [orchestrationExpanded, setOrchestrationExpanded] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  /** Mission monitor dialog — opened from the footer, closed by its own ×. */
  const [missionsOpen, setMissionsOpen] = useState(false);
  /** Meeting room dialog (PATCH v2.24) — one mission bus per open. */
  const [roomBusId, setRoomBusId] = useState<string | null>(null);
  /** Second-level import page (pushed over the roster, see ImportPage). */
  const [importOpen, setImportOpen] = useState(false);
  /**
   * Explicit expand/collapse choices per task id. Running tasks default to
   * expanded so the live conversation is visible without a click; settled
   * runs default to collapsed but stay readable.
   */
  const [conversationToggles, setConversationToggles] = useState<Record<string, boolean>>({});
  /**
   * Durable per-agent thread (PATCH v2.23): loaded on expand and refreshed on
   * every later open. Missing key = never loaded; `null` = loaded with no rows.
   */
  const [agentThreads, setAgentThreads] = useState<Record<string, AgentThreadView | null>>({});
  const [threadToggles, setThreadToggles] = useState<Record<string, boolean>>({});
  const [threadLoading, setThreadLoading] = useState<Record<string, boolean>>({});
  /** Per-model context windows — the same map the backend budgets from. */
  const [modelContextLengths, setModelContextLengths] = useState<Record<string, number>>({});
  /** Model inherited when an agent leaves its model field empty. */
  const [fallbackModel, setFallbackModel] = useState("");
  /** Models the planner picker offers: the config catalogue plus the main model. */
  const [plannerModels, setPlannerModels] = useState<string[]>([]);
  /**
   * Rows for the planner picker: the configured id first (it may no longer be
   * in the catalogue after a provider change), then every known model. `""` is
   * the inherit row, so blank entries are dropped here.
   */
  const plannerModelOptions = Array.from(
    new Set([orchestration.planner_model?.trim() ?? "", ...plannerModels].filter(Boolean)),
  );
  /** In-progress edit, scoped to the model id it was typed for. */
  const [contextEdit, setContextEdit] = useState<{ model: string; value: string } | null>(null);

  const refreshAgents = async () => {
    const updated = await listSubAgents();
    setAgents(updated);
    onAgentsChange(updated.filter((a) => a.enabled).length);
  };

  useEffect(() => {
    refreshAgents().catch(console.error);
    getAgentOrchestration().then(setOrchestration).catch(console.error);
    // Context windows are keyed by model id, so one read covers every agent.
    getConfig()
      .then((cfg) => {
        setModelContextLengths(cfg.model_context_lengths ?? {});
        setFallbackModel(cfg.model);
        // The same list the composer offers, and the main model even when the
        // catalogue is empty, so the picker always has something to show.
        setPlannerModels(
          Array.from(new Set([...(cfg.model_catalog ?? []), cfg.model].filter(Boolean))),
        );
      })
      .catch(console.error);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // The `+agent` roster follows the agent list: it decides whether a card gets
  // a "New chat" button and which `+token` that button seeds.
  useEffect(() => {
    let cancelled = false;
    listAgentMentions()
      .then((list) => {
        if (cancelled) return;
        setMentions(Object.fromEntries(list.map((m) => [m.id, m])));
      })
      .catch(console.error);
    return () => {
      cancelled = true;
    };
  }, [agents]);

  async function handleRefresh() {
    setRefreshing(true);
    try {
      // Refresh is the only discovery trigger: it rescans agents/ and replaces
      // agents/index.yaml, then returns the merged roster.
      const refreshed = await refreshSubAgentIndex();
      setAgents(refreshed);
      onAgentsChange(refreshed.filter((a) => a.enabled).length);
    } catch (e) {
      console.error(e);
    } finally {
      setRefreshing(false);
    }
  }

  async function handleToggleAgent(agent: SubAgent) {
    // A broken definition has no prompt to run; repairing (or deleting) it is
    // the only meaningful action until the file parses again.
    if (agent.parse_error) return;
    try {
      const saved = await saveSubAgent({ ...agent, enabled: !agent.enabled });
      const newList = agents.map((a) => (a.id === agent.id ? saved : a));
      setAgents(newList);
      onAgentsChange(newList.filter((a) => a.enabled).length);
    } catch (e) {
      console.error(e);
    }
  }

  async function handleSaveAgent() {
    if (!draft || !draft.agent.name.trim()) return;
    setSaving(true);
    setSaveError(null);
    try {
      await saveSubAgent(draftToAgent(draft));
      await refreshAgents();
      setDraft(null);
      setContextEdit(null);
      setProbe(null);
    } catch (e) {
      setSaveError(String(e));
    } finally {
      setSaving(false);
    }
  }

  /**
   * Persist the context-window edit for the model currently selected in the
   * draft. It is stored per model id (shared by every agent using it) and read
   * by the backend on each request, so it must be saved outside the agent draft.
   */
  async function commitContextWindow() {
    if (!draft || !contextEdit) return;
    const model = activeModelFor(draft.agent);
    if (!model || contextEdit.model !== model) return;

    const raw = contextEdit.value.trim();
    const parsed = raw === "" ? null : Math.floor(Number(raw));
    if (parsed !== null && (!Number.isFinite(parsed) || parsed <= 0)) {
      // Drop an invalid edit instead of leaving the field stuck on "abc".
      setContextEdit(null);
      return;
    }

    try {
      await setModelContextLength(model, parsed);
      setModelContextLengths((prev) => {
        const next = { ...prev };
        if (parsed === null) delete next[model];
        else next[model] = parsed;
        return next;
      });
      setContextEdit(null);
    } catch (e) {
      setSaveError(String(e));
    }
  }

  async function handleDeleteAgent(agent: SubAgent) {
    if (!canDeleteAgent(agent)) return;
    const file = agentFile(agent);
    if (file.startsWith("custom/") && !window.confirm(t("agents.deleteCustomConfirm", { name: agent.name }))) {
      return;
    }
    try {
      await deleteSubAgent(agent.id);
      const updated = agents.filter((a) => a.id !== agent.id);
      setAgents(updated);
      onAgentsChange(updated.filter((a) => a.enabled).length);
    } catch (e) {
      window.alert(String(e));
    }
  }

  async function handleSaveOrchestration(updated: AgentOrchestration) {
    setOrchestration(updated);
    await saveAgentOrchestration(updated).catch(console.error);
  }

  async function handleProbe() {
    if (!draft) return;
    const agent = draftToAgent(draft);
    setProbe({ status: "running", text: t("agents.probing") });
    try {
      if (agent.agent_type === "cli") {
        const result = await probeAgentCli(agent.cli.command, ["--version"]);
        const exit =
          result.exit_code === null || result.exit_code === undefined
            ? ""
            : ` (exit code ${result.exit_code})`;
        setProbe({
          status: "ok",
          text: `${result.resolved_path}${exit}\n${result.output.trim() || t("common.empty")}`,
        });
      } else if (agent.agent_type === "cloud") {
        const result = await probeAgentCloud(
          agent.cloud.endpoint,
          agent.cloud.token,
          agent.cloud.headers,
        );
        const statusLine = result.status ? `HTTP ${result.status}` : t("agents.cloudUnreachable");
        setProbe({
          status: result.reachable ? "ok" : "error",
          text: `${result.endpoint}\n${statusLine}\n${result.detail}`.trim(),
        });
      }
    } catch (e) {
      setProbe({ status: "error", text: String(e) });
    }
  }

  /** Model the draft will actually run on (empty field inherits the main one). */
  const activeModelFor = (agent: SubAgent): string =>
    (agent.model ?? "").trim() || fallbackModel.trim();

  const updateDraft = (patch: Partial<AgentDraft>) => {
    setDraft((prev) => (prev ? { ...prev, ...patch } : prev));
  };

  const updateAgent = (patch: Partial<SubAgent>) => {
    setDraft((prev) => (prev ? { ...prev, agent: { ...prev.agent, ...patch } } : prev));
  };

  const updateCli = (patch: Partial<CliAgentSettings>) => {
    setDraft((prev) =>
      prev ? { ...prev, agent: { ...prev.agent, cli: { ...prev.agent.cli, ...patch } } } : prev
    );
  };

  const updateCloud = (patch: Partial<CloudAgentSettings>) => {
    setDraft((prev) =>
      prev ? { ...prev, agent: { ...prev.agent, cloud: { ...prev.agent.cloud, ...patch } } } : prev
    );
  };

  function toggleAllowedTool(tool: string) {
    if (!draft) return;
    const has = draft.agent.allowed_tools.includes(tool);
    updateAgent({
      allowed_tools: has
        ? draft.agent.allowed_tools.filter((entry) => entry !== tool)
        : [...draft.agent.allowed_tools, tool],
    });
  }

  function openPromptEditor() {
    if (!draft) return;
    setPromptDraft(draft.agent.system_prompt ?? "");
    setIsPromptEditorOpen(true);
  }

  function applyPromptEditor(markdown: string) {
    updateAgent({ system_prompt: markdown });
    setIsPromptEditorOpen(false);
  }

  const statusIcon = (agentId: string) => {
    const s = agentStatuses[agentId];
    if (!s || s.status === "idle") return null;
    if (s.status === "running") return (
      <span className="agent-status-badge running">
        <FontAwesomeIcon icon={faGear} spin />
        {t("agents.statusRunning")}
      </span>
    );
    if (s.status === "done") return (
      <span className="agent-status-badge done">
        <FontAwesomeIcon icon={faCheck} />
        {t("agents.statusDone")}
      </span>
    );
    if (s.status === "error") return (
      <span className="agent-status-badge error">
        <FontAwesomeIcon icon={faXmark} />
        {t("agents.statusError")}
      </span>
    );
    return null;
  };

  /** Compact one-line summary of what the agent runs. */
  const agentTarget = (agent: SubAgent): string => {
    if (agent.agent_type === "cli") {
      const model = agent.model?.trim();
      // Mirror the backend: `{model}` templates only render once a model is
      // configured, and a literal `-m <id>` applies either way.
      const needsModel = agent.cli.model_args.some((arg) => arg.includes("{model}"));
      const modelArgs =
        needsModel && !model
          ? []
          : agent.cli.model_args.map((arg) =>
              model ? arg.replace(/\{model\}/g, model) : arg
            );
      return (
        [agent.cli.command, ...agent.cli.args, ...modelArgs].join(" ").trim() ||
        t("agents.noCommand")
      );
    }
    if (agent.agent_type === "cloud") {
      return agent.cloud.endpoint.trim() || t("agents.noEndpoint");
    }
    return agent.model?.trim() || t("agents.inheritModel");
  };

  const renderTypeSpecificForms = () => {
    if (!draft) return null;
    const { agent } = draft;

    if (agent.agent_type === "cli") {
      return (
        <>
          <div className="agent-editor-section-title">{t("agents.cliSection")}</div>
          <label>
            {t("agents.cliCommand")}
            <input
              value={agent.cli.command}
              onChange={(e) => updateCli({ command: e.target.value })}
              placeholder={t("agents.cliCommandPlaceholder")}
            />
            <small className="agent-field-hint">{t("agents.cliCommandHint")}</small>
          </label>
          <label>
            {t("agents.cliArgs")}
            <textarea
              rows={4}
              value={draft.argsText}
              onChange={(e) => updateDraft({ argsText: e.target.value })}
              placeholder={"run\n{prompt}"}
            />
            <small className="agent-field-hint">{t("agents.cliArgsHint")}</small>
          </label>
          <label>
            {t("agents.cliPromptVia")}
            <Dropdown
              label={t("agents.cliPromptVia")}
              compact
              value={agent.cli.prompt_via}
              onChange={(prompt_via) => updateCli({ prompt_via })}
              options={[
                { value: "arg", label: t("agents.cliPromptViaArg") },
                { value: "stdin", label: t("agents.cliPromptViaStdin") },
              ]}
            />
            <small className="agent-field-hint">{t("agents.cliPromptViaHint")}</small>
          </label>
          <label>
            {t("agents.cliModelArgs")}
            <textarea
              rows={2}
              value={draft.modelArgsText}
              onChange={(e) => updateDraft({ modelArgsText: e.target.value })}
              placeholder={"-m\nopencode-go/deepseek-v4.1-flash"}
            />
            <small className="agent-field-hint">{t("agents.cliModelArgsHint")}</small>
          </label>
          <label>
            {t("agents.cliEnv")}
            <textarea
              rows={2}
              value={draft.envText}
              onChange={(e) => updateDraft({ envText: e.target.value })}
              placeholder={"KEY=VALUE"}
            />
            <small className="agent-field-hint">{t("agents.cliEnvHint")}</small>
          </label>
          <label>
            {t("agents.timeout")}
            <input
              type="number"
              min={0}
              max={7200}
              value={agent.cli.default_timeout_seconds}
              onChange={(e) =>
                updateCli({
                  default_timeout_seconds: parseTimeoutSeconds(
                    e.target.value,
                    DEFAULT_CLI_TIMEOUT_SECONDS,
                  ),
                })
              }
            />
            <small className="agent-field-hint">{t("agents.timeoutHint")}</small>
          </label>
        </>
      );
    }

    if (agent.agent_type === "cloud") {
      return (
        <>
          <div className="agent-editor-section-title">{t("agents.cloudSection")}</div>
          <label>
            {t("agents.cloudEndpoint")}
            <input
              value={agent.cloud.endpoint}
              onChange={(e) => updateCloud({ endpoint: e.target.value })}
              placeholder={t("agents.cloudEndpointPlaceholder")}
            />
          </label>
          <label>
            {t("agents.cloudToken")}
            <input
              type="password"
              value={agent.cloud.token}
              onChange={(e) => updateCloud({ token: e.target.value })}
              placeholder={t("agents.cloudTokenPlaceholder")}
            />
            <small className="agent-field-hint">{t("agents.cloudTokenHint")}</small>
          </label>
          <label>
            {t("agents.cloudHeaders")}
            <textarea
              rows={2}
              value={draft.headersText}
              onChange={(e) => updateDraft({ headersText: e.target.value })}
              placeholder={"X-Api-Version=2026-01-01"}
            />
          </label>
          <label>
            {t("agents.cloudBodyTemplate")}
            <textarea
              rows={4}
              value={agent.cloud.body_template}
              onChange={(e) => updateCloud({ body_template: e.target.value })}
              placeholder={'{"messages":[{"role":"user","content":"{prompt}"}]}'}
            />
            <small className="agent-field-hint">{t("agents.cloudBodyTemplateHint")}</small>
          </label>
          <label>
            {t("agents.cloudResultPath")}
            <input
              value={agent.cloud.result_path}
              onChange={(e) => updateCloud({ result_path: e.target.value })}
              placeholder="choices.0.message.content"
            />
            <small className="agent-field-hint">{t("agents.cloudResultPathHint")}</small>
          </label>
          <label>
            {t("agents.cloudPollUrl")}
            <input
              value={agent.cloud.poll_url}
              onChange={(e) => updateCloud({ poll_url: e.target.value })}
              placeholder="https://api.example.com/jobs/{id}"
            />
            <small className="agent-field-hint">{t("agents.cloudPollUrlHint")}</small>
          </label>
          {agent.cloud.poll_url.trim() && (
            <>
              <div className="agent-editor-row">
                <label style={{ flex: 1 }}>
                  {t("agents.cloudPollIdPath")}
                  <input
                    value={agent.cloud.poll_id_path}
                    onChange={(e) => updateCloud({ poll_id_path: e.target.value })}
                  />
                </label>
                <label style={{ flex: 1 }}>
                  {t("agents.cloudPollStatusPath")}
                  <input
                    value={agent.cloud.poll_status_path}
                    onChange={(e) => updateCloud({ poll_status_path: e.target.value })}
                  />
                </label>
                <label style={{ flex: 1 }}>
                  {t("agents.cloudPollInterval")}
                  <input
                    type="number"
                    min={1}
                    max={3600}
                    value={agent.cloud.poll_interval_seconds}
                    onChange={(e) =>
                      updateCloud({
                        poll_interval_seconds: Math.max(1, Number(e.target.value) || 5),
                      })
                    }
                  />
                </label>
              </div>
              <div className="agent-editor-row">
                <label style={{ flex: 1 }}>
                  {t("agents.cloudPollFirstDelay")}
                  <input
                    type="number"
                    min={0}
                    max={600}
                    value={agent.cloud.poll_first_delay_seconds ?? 0}
                    onChange={(e) =>
                      updateCloud({
                        poll_first_delay_seconds: Math.max(0, Number(e.target.value) || 0),
                      })
                    }
                  />
                </label>
                <label style={{ flex: 1 }}>
                  {t("agents.cloudPollMethod")}
                  <select
                    value={agent.cloud.poll_method || "get"}
                    onChange={(e) => updateCloud({ poll_method: e.target.value })}
                  >
                    <option value="get">GET</option>
                    <option value="post">POST</option>
                  </select>
                </label>
              </div>
              <label>
                {t("agents.cloudPollDoneValues")}
                <textarea
                  rows={2}
                  value={draft.doneValuesText}
                  onChange={(e) => updateDraft({ doneValuesText: e.target.value })}
                  placeholder={"completed\nsucceeded"}
                />
              </label>
              <label>
                {t("agents.cloudPollFailedValues")}
                <textarea
                  rows={2}
                  value={draft.failedValuesText}
                  onChange={(e) => updateDraft({ failedValuesText: e.target.value })}
                  placeholder={"failed\nerror"}
                />
              </label>
            </>
          )}
          <label>
            {t("agents.timeout")}
            <input
              type="number"
              min={0}
              max={7200}
              value={agent.cloud.timeout_seconds}
              onChange={(e) =>
                updateCloud({
                  timeout_seconds: parseTimeoutSeconds(
                    e.target.value,
                    DEFAULT_CLOUD_TIMEOUT_SECONDS,
                  ),
                })
              }
            />
            <small className="agent-field-hint">{t("agents.cloudTimeoutHint")}</small>
          </label>
          <label>
            {t("agents.cloudRequestTimeout")}
            <input
              type="number"
              min={0}
              max={7200}
              value={agent.cloud.request_timeout_seconds ?? 0}
              onChange={(e) =>
                updateCloud({
                  request_timeout_seconds: Math.max(0, Number(e.target.value) || 0),
                })
              }
            />
            <small className="agent-field-hint">{t("agents.cloudRequestTimeoutHint")}</small>
          </label>
        </>
      );
    }

    // ── llm ──
    const activeModel = activeModelFor(agent);
    const storedContext = activeModel ? modelContextLengths[activeModel] : undefined;
    const contextText =
      contextEdit && contextEdit.model === activeModel
        ? contextEdit.value
        : storedContext !== undefined
          ? String(storedContext)
          : "";
    return (
      <>
        <label>
          <div className="field-title-row">
            <span>{t("agents.systemPrompt")}</span>
            <button type="button" className="inline-edit-btn" onClick={openPromptEditor}>
              {t("common.edit")}
            </button>
          </div>
          <textarea
            rows={6}
            value={agent.system_prompt}
            onChange={(e) => updateAgent({ system_prompt: e.target.value })}
            placeholder={t("agents.systemPromptPlaceholder")}
          />
        </label>
        <div className="agent-editor-section-title">{t("agents.modelLimits")}</div>
        <label>
          {t("agents.model")}
          <input
            value={agent.model ?? ""}
            onChange={(e) => {
              // The window belongs to the model id, not to the draft: never
              // carry a pending value over to a different model.
              setContextEdit(null);
              updateAgent({ model: e.target.value || undefined });
            }}
            placeholder={t("agents.modelPlaceholder")}
          />
          <small className="agent-field-hint">{t("agents.modelHint")}</small>
        </label>
        <label>
          {t("agents.contextWindow")}
          <input
            type="number"
            min={1}
            step={1024}
            value={contextText}
            disabled={!activeModel}
            onChange={(e) =>
              setContextEdit({ model: activeModel, value: e.target.value })
            }
            onBlur={() => void commitContextWindow()}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                void commitContextWindow();
              }
            }}
            placeholder={t("agents.contextWindowPlaceholder")}
          />
          <small className="agent-field-hint">{t("agents.contextWindowHint")}</small>
        </label>
        <div className="agent-editor-row">
          <label style={{ flex: 1 }}>
            {t("agents.maxTokens")}
            <input
              type="number"
              min={512}
              max={128000}
              value={agent.max_complete_tokens ?? ""}
              onChange={(e) =>
                updateAgent({
                  max_complete_tokens: e.target.value ? Number(e.target.value) : undefined,
                })
              }
              placeholder={t("agents.maxTokensPlaceholder")}
            />
          </label>
          <label style={{ flex: 1 }}>
            {t("agents.temperature")}
            <input
              type="number"
              min={0}
              max={2}
              step={0.1}
              value={agent.temperature ?? ""}
              onChange={(e) =>
                updateAgent({ temperature: e.target.value ? Number(e.target.value) : undefined })
              }
              placeholder={t("agents.temperaturePlaceholder")}
            />
          </label>
          <label style={{ flex: 1 }}>
            {t("agents.maxIterations")}
            <input
              type="number"
              min={0}
              max={500}
              value={agent.max_iterations}
              onChange={(e) =>
                updateAgent({
                  max_iterations:
                    e.target.value === ""
                      ? 0
                      : Math.max(0, Math.min(500, Number(e.target.value) || 0)),
                })
              }
            />
            <small className="agent-field-hint">{t("agents.maxIterationsHint")}</small>
          </label>
        </div>
        <div className="agent-editor-section-title">{t("agents.capabilities")}</div>
        <div className="orch-row">
          <span>{t("agents.enableMcp")}</span>
          <label className="toggle-switch">
            <input
              type="checkbox"
              checked={agent.enable_mcp ?? false}
              onChange={(e) => updateAgent({ enable_mcp: e.target.checked })}
            />
            <span className="toggle-switch-slider" />
          </label>
        </div>
        <small className="agent-field-hint">{t("agents.enableMcpHint")}</small>
        <label>
          <div className="field-title-row">
            <span>{t("agents.allowedTools")}</span>
            <span className="agent-tool-quick">
              <button
                type="button"
                className="inline-edit-btn"
                onClick={() =>
                  updateAgent({
                    allowed_tools: Array.from(
                      new Set([...agent.allowed_tools, ...KNOWN_TOOLS.map((tool) => tool.id)])
                    ),
                  })
                }
              >
                {t("common.all")}
              </button>
              <button
                type="button"
                className="inline-edit-btn"
                onClick={() => updateAgent({ allowed_tools: [] })}
              >
                {t("common.none")}
              </button>
            </span>
          </div>
          <div className="agent-tool-checkboxes">
            {KNOWN_TOOLS.map((tool) => (
              <label key={tool.id} className="agent-tool-checkbox">
                <input
                  type="checkbox"
                  checked={agent.allowed_tools.includes(tool.id)}
                  onChange={() => toggleAllowedTool(tool.id)}
                />
                <span className="agent-tool-text">
                  <span className="agent-tool-name">{tool.label}</span>
                  <span className="agent-tool-hint">{t(tool.hintKey)}</span>
                </span>
              </label>
            ))}
          </div>
        </label>
      </>
    );
  };

  const enabledCount = agents.filter((agent) => agent.enabled).length;
  const filterCounts: Record<StatusFilter, number> = {
    all: agents.length,
    enabled: enabledCount,
    disabled: agents.length - enabledCount,
  };
  // Enablement filter and search compose: the segmented control narrows the
  // roster, the input narrows it further. Counts on the segments always
  // describe the whole roster so they do not collapse while searching.
  const statusAgents = agents.filter((agent) =>
    statusFilter === "all" ? true : statusFilter === "enabled" ? agent.enabled : !agent.enabled,
  );
  const query = search.trim().toLowerCase();
  const visibleAgents = query
    ? statusAgents.filter((agent) =>
        [agent.name, agent.description, agent.id, agentFile(agent), agentCategory(agent)].some(
          (value) => value.toLowerCase().includes(query),
        ),
      )
    : statusAgents;

  /** Newest transcript per agent — a re-run replaces the previous one. */
  const transcriptByAgent = useMemo(() => {
    const byAgent = new Map<string, AgentTranscriptTask>();
    for (const task of Object.values(agentTranscripts ?? {})) {
      const current = byAgent.get(task.agent_id);
      if (!current) {
        byAgent.set(task.agent_id, task);
        continue;
      }
      const taskLive = task.status === "running";
      const currentLive = current.status === "running";
      // A live run always wins: two parallel runs of one agent settle in
      // arbitrary order, and the finished one must not hide the running one.
      if (taskLive !== currentLive) {
        if (taskLive) byAgent.set(task.agent_id, task);
        continue;
      }
      if (task.updated_at >= current.updated_at) byAgent.set(task.agent_id, task);
    }
    return byAgent;
  }, [agentTranscripts]);

  /**
   * Tasks that were open while running.
   *
   * A run must not fold the instant it settles — that is exactly when its
   * answer gets read. The default is therefore latched: once a running task
   * has been shown expanded, it stays expanded until the user closes it. Only
   * runs the panel never watched (sidebar closed) start collapsed.
   */
  const runningTaskIds = useMemo(
    () =>
      Object.values(agentTranscripts ?? {})
        .filter((task) => task.status === "running")
        .map((task) => task.task_id)
        .join("\u0000"),
    [agentTranscripts],
  );
  useEffect(() => {
    if (!runningTaskIds) return;
    setConversationToggles((prev) => {
      let next: Record<string, boolean> | null = null;
      for (const taskId of runningTaskIds.split("\u0000")) {
        if (taskId in prev) continue;
        next ??= { ...prev };
        next[taskId] = true;
      }
      return next ?? prev;
    });
  }, [runningTaskIds]);
  // A task focused from a transcript card's "对话" button: unfold its live
  // conversation and open the agent's durable thread (PATCH v2.23), then bring
  // the thread into view. The body only exists once expanded, so the scroll
  // waits one frame for the state to commit.
  useEffect(() => {
    if (!focusTask) return;
    setConversationToggles((prev) =>
      prev[focusTask.taskId] ? prev : { ...prev, [focusTask.taskId]: true },
    );
    const focusedAgent = Object.values(agentTranscripts ?? {}).find(
      (task) => task.task_id === focusTask.taskId,
    )?.agent_id;
    if (focusedAgent && !threadToggles[focusedAgent]) {
      toggleAgentThread(focusedAgent, true);
    }
    const frame = window.requestAnimationFrame(() => {
      const target = focusedAgent
        ? document.getElementById(`agent-thread-${focusedAgent}`)
        : document.getElementById(`agent-conversation-${focusTask.taskId}`);
      target?.scrollIntoView({ block: "nearest" });
    });
    return () => window.cancelAnimationFrame(frame);
  }, [focusTask]);

  // A transcript card's "会议室" opens the room for its mission bus (PATCH
  // v2.24). The room's × clears `roomBusId` locally; the next click bumps `seq`
  // and reopens it.
  useEffect(() => {
    if (!roomFocus) return;
    setRoomBusId(roomFocus.busId);
  }, [roomFocus]);

  /**
   * Open / close one agent's thread and (re)load its rows (PATCH v2.23). Every
   * open refetches, so the newest messages of a run that just settled show up
   * without a panel remount.
   */
  function toggleAgentThread(agentId: string, open?: boolean) {
    const next = open ?? !threadToggles[agentId];
    setThreadToggles((prev) => (Boolean(prev[agentId]) === next ? prev : { ...prev, [agentId]: next }));
    if (!next) return;
    setThreadLoading((prev) => ({ ...prev, [agentId]: true }));
    getAgentThread(agentId, 200)
      .then((view) => setAgentThreads((prev) => ({ ...prev, [agentId]: view })))
      .catch((error) => {
        console.error(error);
        setAgentThreads((prev) => ({ ...prev, [agentId]: null }));
      })
      .finally(() => setThreadLoading((prev) => ({ ...prev, [agentId]: false })));
  }

  // Live rows on the agent thread route (PATCH v2.26): a row appended by a
  // running chat turn or task run lands in the panel's thread block without a
  // reopen. Tokens are ignored here — the block draws rows, not drafts.
  useEffect(() => {
    let disposed = false;
    const unlisten: Array<() => void> = [];
    listen<AgentMbusRouteEvent>("agent-mbus-route", (event) => {
      const payload = event.payload;
      if (!payload || payload.kind !== "row" || !payload.row) return;
      if (payload.session_id && sessionId && payload.session_id !== sessionId) return;
      const row = payload.row;
      setAgentThreads((prev) => {
        const view = prev[payload.agent_id];
        if (!view) return prev;
        if (view.messages.some((message) => message.id === row.id)) return prev;
        return {
          ...prev,
          [payload.agent_id]: {
            ...view,
            messages: [...view.messages, row],
            total: view.total + 1,
          },
        };
      });
    })
      .then((un) => {
        if (disposed) un();
        else unlisten.push(un);
      })
      .catch((error) => console.error("Failed to listen for agent thread rows:", error));
    return () => {
      disposed = true;
      for (const un of unlisten) un();
    };
  }, [sessionId]);

  /**
   * One stored thread message → the compact log rows the panel draws: the
   * assistant's text, its tool calls, tool results, and the user-role rows
   * (task brief, chat, mbus delivery). Reasoning text is never persisted.
   */
  const groups: Array<{ category: string; agents: SubAgent[] }> = [];
  for (const agent of visibleAgents) {
    const category = agentCategory(agent);
    let group = groups.find((entry) => entry.category === category);
    if (!group) {
      group = { category, agents: [] };
      groups.push(group);
    }
    group.agents.push(agent);
  }
  groups.sort((left, right) => {
    const rank = (category: string) => (category === "custom" ? 0 : category === "" ? 2 : 1);
    return rank(left.category) - rank(right.category) || left.category.localeCompare(right.category);
  });
  for (const group of groups) {
    // Name order only. Toggling an agent must not move its row: sorting by
    // `enabled` made the item the user just clicked jump away under the
    // cursor, and it broke the muscle memory of the list.
    group.agents.sort((left, right) => left.name.localeCompare(right.name));
  }
  const groupLabel = (category: string): string => {
    if (category === "custom") return t("agents.groupCustom");
    if (category === "") return t("agents.groupUncategorized");
    return category;
  };

  if (importOpen) {
    return (
      <ImportPage
        source="agents"
        onBack={() => setImportOpen(false)}
        onImported={refreshAgents}
      />
    );
  }

  return (
    <>
      <div className="panel-header">
        <h2>{t("agents.title")}</h2>
        <div className="agents-header-actions">
          <button className="close-btn" onClick={onClose} aria-label={t("common.collapse")}>
            <FontAwesomeIcon icon={faAnglesLeft} />
          </button>
        </div>
      </div>

      {draft ? (
        /* ── Agent Editor ── */
        <div className="agent-editor">
          <label>
            {t("agents.typeLabel")}
            <div className="agent-type-switch">
              {AGENT_TYPES.map((type) => (
                <button
                  key={type}
                  type="button"
                  className={`agent-type-option${draft.agent.agent_type === type ? " active" : ""}`}
                  onClick={() =>
                    updateAgent({
                      agent_type: type,
                      ...(type === "llm" && draft.agent.allowed_tools.length === 0
                        ? { allowed_tools: [...DEFAULT_LLM_TOOLS] }
                        : {}),
                    })
                  }
                  disabled={draft.typeLocked}
                >
                  {t(TYPE_LABEL_KEYS[type])}
                </button>
              ))}
            </div>
            <small className="agent-field-hint">
              {draft.typeLocked ? t("agents.typeLockedHint") : t("agents.typeHint")}
            </small>
          </label>

          <label>
            {t("agents.name")}
            <input
              value={draft.agent.name}
              onChange={(e) => updateAgent({ name: e.target.value })}
              placeholder={t("agents.namePlaceholder")}
            />
          </label>
          <label>
            {t("agents.description")}
            <input
              value={draft.agent.description}
              onChange={(e) => updateAgent({ description: e.target.value })}
              placeholder={t("agents.descriptionPlaceholder")}
            />
          </label>

          {draft.agent.agent_type === "llm" && (
            <div className="agent-editor-row">
              <label className="agent-emoji-field">
                {t("agents.emoji")}
                <input
                  value={draft.agent.emoji ?? ""}
                  maxLength={16}
                  onChange={(e) => updateAgent({ emoji: e.target.value || undefined })}
                  placeholder="🤖"
                />
                <small className="agent-field-hint">{t("agents.emojiHint")}</small>
              </label>
              <label style={{ flex: 1 }}>
                {t("agents.color")}
                <input
                  value={draft.agent.color ?? ""}
                  onChange={(e) => updateAgent({ color: e.target.value || undefined })}
                  placeholder="purple"
                />
                <small className="agent-field-hint">{t("agents.colorHint")}</small>
              </label>
            </div>
          )}

          {draft.agent.agent_type === "llm" && (
            <small className="agent-field-hint agent-source-file">
              {draft.agent.file
                ? t("agents.sourceFile", { file: draft.agent.file })
                : t("agents.definitionStorageHint")}
            </small>
          )}

          {renderTypeSpecificForms()}

          {draft.agent.agent_type !== "llm" && (
            <div className="orch-row">
              <span>{t("agents.requireApproval")}</span>
              <label className="toggle-switch">
                <input
                  type="checkbox"
                  checked={draft.agent.require_approval}
                  onChange={(e) => updateAgent({ require_approval: e.target.checked })}
                />
                <span className="toggle-switch-slider" />
              </label>
            </div>
          )}
          {draft.agent.agent_type !== "llm" && (
            <small className="agent-field-hint">{t("agents.requireApprovalHint")}</small>
          )}

          {draft.agent.agent_type !== "llm" && (
            <div className="cli-agent-probe-row">
              <button type="button" className="btn-secondary" onClick={handleProbe}>
                {t("agents.probe")}
              </button>
              <span className="agent-field-hint">
                {draft.agent.agent_type === "cli" ? t("agents.probeCliHint") : t("agents.probeCloudHint")}
              </span>
            </div>
          )}
          {probe && <pre className={`cli-agent-probe-result ${probe.status}`}>{probe.text}</pre>}

          {saveError && <div className="agent-save-error">{saveError}</div>}

          <div className="editor-actions">
            <button
              className="btn-primary"
              onClick={handleSaveAgent}
              disabled={!draft.agent.name.trim() || saving}
            >
              {saving ? t("common.saving") : t("common.save")}
            </button>
            <button
              className="btn-secondary"
              onClick={() => {
                setDraft(null);
                setContextEdit(null);
                setProbe(null);
                setSaveError(null);
              }}
            >
              {t("common.cancel")}
            </button>
          </div>

          {isPromptEditorOpen && (
            <PromptEditorModal
              title={t("agents.promptEditor.title")}
              ariaLabel={t("agents.promptEditor.aria")}
              content={promptDraft}
              placeholder={t("agents.promptEditor.placeholder")}
              onCancel={() => setIsPromptEditorOpen(false)}
              onDone={applyPromptEditor}
            />
          )}
        </div>
      ) : (
        <>
          {/* ── Orchestration Settings ── */}
          <div className="orchestration-settings">
            {/* The master switch owns the row; the fold's trigger sits right
                after its label, so the collapsed state still says whether the
                feature is on (interface-design.md §Disclosure row). */}
            <div className="orch-row">
              <span className="orch-master-label">
                {t("agents.enableMode")}
                <button
                  type="button"
                  className="text-btn orch-more"
                  onClick={() => setOrchestrationExpanded((expanded) => !expanded)}
                  aria-expanded={orchestrationExpanded}
                  aria-controls="agents-orchestration-advanced"
                  title={t("agents.orchestration")}
                >
                  {t("agents.moreSettings")}
                  <span className="section-toggle-chevron">
                    <FontAwesomeIcon icon={orchestrationExpanded ? faChevronUp : faChevronDown} />
                  </span>
                </button>
              </span>
              <label className="toggle-switch">
                <input
                  type="checkbox"
                  checked={useAgentsEnabled}
                  onChange={(e) => {
                    const checked = e.target.checked;
                    onToggleUseAgents(checked);
                    handleSaveOrchestration({ ...orchestration, use_agents: checked });
                  }}
                />
                <span className="toggle-switch-slider" />
              </label>
            </div>

            {orchestrationExpanded && (
              <div className="orch-body" id="agents-orchestration-advanced">
                {/* Planning and selection are their own switches inside the
                    disclosure: with planning off `call_subagent` stays and the
                    main agent delegates by hand instead of every turn running
                    a mission. Both are inert while the master switch is off. */}
                <div className="orch-row">
                  <span>{t("agents.autoPlan")}</span>
                  <label className="toggle-switch">
                    <input
                      type="checkbox"
                      checked={autoPlanEnabled}
                      disabled={!useAgentsEnabled}
                      onChange={(e) => {
                        const checked = e.target.checked;
                        onToggleAutoPlan(checked);
                        handleSaveOrchestration({ ...orchestration, auto_plan: checked });
                      }}
                    />
                    <span className="toggle-switch-slider" />
                  </label>
                </div>
                <div className="agent-field-hint">{t("agents.autoPlanHint")}</div>

                <div className="orch-row">
                  <span>{t("agents.autoConfigure")}</span>
                  <label className="toggle-switch">
                    <input
                      type="checkbox"
                      checked={orchestration.auto_configure}
                      disabled={!useAgentsEnabled || !autoPlanEnabled}
                      onChange={(e) =>
                        handleSaveOrchestration({ ...orchestration, auto_configure: e.target.checked })
                      }
                    />
                    <span className="toggle-switch-slider" />
                  </label>
                </div>
                <div className="agent-field-hint">{t("agents.autoConfigureHint")}</div>

                <div className="orch-row">
                  <span>{t("agents.plannerModel")}</span>
                  <Dropdown
                    className="orch-select"
                    label={t("agents.plannerModel")}
                    compact
                    value={orchestration.planner_model ?? ""}
                    onChange={(model) =>
                      // Empty means inherit; the backend normalizes the same way,
                      // so a blank pick and an absent field cannot disagree.
                      handleSaveOrchestration({ ...orchestration, planner_model: model || null })
                    }
                    options={[
                      {
                        value: "",
                        label: t("agents.plannerModelInherit", {
                          model: fallbackModel.trim() || "…",
                        }),
                      },
                      ...plannerModelOptions.map((model) => ({ value: model, label: model })),
                    ]}
                  />
                </div>
                <div className="agent-field-hint">{t("agents.plannerModelHint")}</div>

                <div className="orch-row">
                  <span>{t("agents.mbus")}</span>
                  <label className="toggle-switch">
                    <input
                      type="checkbox"
                      checked={orchestration.mbus_enabled}
                      onChange={(e) =>
                        handleSaveOrchestration({ ...orchestration, mbus_enabled: e.target.checked })
                      }
                    />
                    <span className="toggle-switch-slider" />
                  </label>
                </div>
                <div className="agent-field-hint">{t("agents.mbusHint")}</div>

                <div className="orch-row">
                  <span>{t("agents.mbusPairLimit")}</span>
                  <input
                    className="orch-number"
                    type="number"
                    min={0}
                    max={20}
                    value={orchestration.mbus_pair_limit}
                    disabled={!orchestration.mbus_enabled}
                    onChange={(e) => {
                      // 0 is meaningful (cap off), so an empty field must fall back
                      // to the default rather than silently disabling the cap.
                      const raw = e.target.value.trim();
                      const parsed = raw === "" ? 4 : Number(raw);
                      const value = Number.isFinite(parsed)
                        ? Math.max(0, Math.min(20, Math.trunc(parsed)))
                        : 4;
                      handleSaveOrchestration({ ...orchestration, mbus_pair_limit: value });
                    }}
                  />
                </div>
                <div className="agent-field-hint">{t("agents.mbusPairLimitHint")}</div>

                <div className="orch-row">
                  <span>{t("agents.executionMode")}</span>
                  <Dropdown
                    className="orch-select"
                    label={t("agents.executionMode")}
                    compact
                    value={orchestration.mode}
                    onChange={(mode) =>
                      handleSaveOrchestration({ ...orchestration, mode: mode as "parallel" | "sequential" })
                    }
                    options={[
                      { value: "parallel", label: t("agents.modeParallel") },
                      { value: "sequential", label: t("agents.modeSequential") },
                    ]}
                  />
                </div>

                <div className="orch-row">
                  <span>{t("agents.maxConcurrency")}</span>
                  <input
                    className="orch-number"
                    type="number"
                    min={1}
                    max={10}
                    value={orchestration.max_concurrent}
                    onChange={(e) =>
                      handleSaveOrchestration({ ...orchestration, max_concurrent: Number(e.target.value) || 3 })
                    }
                  />
                </div>
                <div className="orch-row">
                  <span>{t("agents.maxPerAgent")}</span>
                  <input
                    className="orch-number"
                    type="number"
                    min={0}
                    max={10}
                    value={orchestration.max_per_agent}
                    onChange={(e) => {
                      // 0 is meaningful (no per-agent cap: the same agent may
                      // run several instances), so an empty field saves 0.
                      const raw = e.target.value.trim();
                      const parsed = raw === "" ? 0 : Number(raw);
                      const value = Number.isFinite(parsed)
                        ? Math.max(0, Math.min(10, Math.trunc(parsed)))
                        : 0;
                      handleSaveOrchestration({ ...orchestration, max_per_agent: value });
                    }}
                  />
                </div>
                <div className="agent-field-hint">{t("agents.maxPerAgentHint")}</div>
              </div>
            )}
          </div>

          {/* ── Filter ── */}
          <div className="agents-filter">
            <input
              className="panel-search-input"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder={t("agents.searchPlaceholder")}
              aria-label={t("agents.searchPlaceholder")}
            />
            <div
              className="agents-status-filter"
              role="group"
              aria-label={t("agents.filterByStatus")}
            >
              {STATUS_FILTERS.map((value) => (
                <button
                  key={value}
                  type="button"
                  className={`agents-status-filter-btn${statusFilter === value ? " active" : ""}`}
                  aria-pressed={statusFilter === value}
                  onClick={() => setStatusFilter(value)}
                >
                  <span>{t(STATUS_FILTER_LABEL_KEYS[value])}</span>
                  <span className="agents-status-filter-count">{filterCounts[value]}</span>
                </button>
              ))}
            </div>
            <div className="agents-filter-row">
              <span className="agents-count">
                {t("agents.enabledCount", { enabled: enabledCount, total: agents.length })}
              </span>
              <div className="agents-filter-actions">
                <button
                  type="button"
                  className="mcp-action-btn"
                  title={t("agents.rescan")}
                  onClick={handleRefresh}
                  disabled={refreshing}
                >
                  <FontAwesomeIcon icon={faRotateRight} spin={refreshing} />
                </button>
                <button
                  type="button"
                  className="mcp-action-btn"
                  title={t("agents.openFolder")}
                  onClick={() => openAgentsDir().catch(console.error)}
                >
                  <FontAwesomeIcon icon={faFolderOpen} />
                </button>
              </div>
            </div>
          </div>

          {/* ── Agent List ── */}
          <div className="agents-list">
            {agents.length === 0 && (
              <div className="agents-empty">{t("agents.empty")}</div>
            )}
            {agents.length > 0 && visibleAgents.length === 0 && (
              <div className="agents-empty">{t("agents.noResults")}</div>
            )}
            {groups.map((group) => (
              <div key={group.category || "__uncategorized"} className="agent-group">
                <div className="agent-group-title">
                  <span>{groupLabel(group.category)}</span>
                  <span className="agent-group-count">{group.agents.length}</span>
                </div>
                {group.agents.map((agent) => {
                  const st = agentStatuses[agent.id];
                  const mention = mentions[agent.id];
                  return (
                    <div
                      key={agent.id}
                      className="agent-item"
                      onClick={() => {
                        if (!agent.parse_error) handleToggleAgent(agent);
                      }}
                    >
                      <div className="agent-content">
                        <div className="agent-title-row">
                          <label className="toggle-switch" onClick={(e) => e.stopPropagation()}>
                            <input
                              type="checkbox"
                              checked={agent.enabled}
                              disabled={Boolean(agent.parse_error)}
                              onChange={() => handleToggleAgent(agent)}
                            />
                            <span className="toggle-switch-slider" />
                          </label>
                          {agent.emoji && (
                            <span className="agent-emoji" aria-hidden="true">
                              {agent.emoji}
                            </span>
                          )}
                          <span className="agent-name">{agent.name}</span>
                          <span className={`agent-type-badge ${agent.agent_type}`}>
                            {t(TYPE_LABEL_KEYS[agent.agent_type] ?? "agents.typeLlm")}
                          </span>
                          {agent.parse_error && (
                            <span className="agent-status-badge error">
                              <FontAwesomeIcon icon={faTriangleExclamation} />
                              {t("agents.statusError")}
                            </span>
                          )}
                          {statusIcon(agent.id)}
                          <div className="skill-actions" onClick={(e) => e.stopPropagation()}>
                            <button
                              className="mcp-action-btn"
                              title={t("common.edit")}
                              onClick={() => {
                                setProbe(null);
                                setSaveError(null);
                                setContextEdit(null);
                                setDraft(toDraft({ ...agent }));
                              }}
                            >
                              <FontAwesomeIcon icon={faPen} />
                            </button>
                            {canDeleteAgent(agent) && (
                              <button
                                className="mcp-action-btn danger"
                                title={t("common.delete")}
                                onClick={() => handleDeleteAgent(agent)}
                              >
                                <FontAwesomeIcon icon={faXmark} />
                              </button>
                            )}
                          </div>
                        </div>
                        <span className="agent-desc">{agent.description}</span>
                        {agent.parse_error && (
                          <span className="agent-summary error">
                            {t("agents.parseError", { error: agent.parse_error })}
                          </span>
                        )}
                        <div className="agent-target-row">
                          <span className="agent-target">{agentTarget(agent)}</span>
                          {mention && (
                            <button
                              type="button"
                              className="text-btn agent-chat-btn"
                              title={t("agents.chatHint")}
                              onClick={(e) => {
                                // The card toggles the agent on any click.
                                e.stopPropagation();
                                onChatWithAgent(mention);
                              }}
                            >
                              <FontAwesomeIcon icon={faCommentDots} />
                              {t("agents.chat")}
                            </button>
                          )}
                        </div>
                        {st && st.status === "done" && st.summary && (
                          <span className="agent-summary">
                            <FontAwesomeIcon icon={faCheck} />
                            {st.summary}
                          </span>
                        )}
                        {st && st.status === "error" && st.error && (
                          <span className="agent-summary error">
                            <FontAwesomeIcon icon={faXmark} />
                            {st.error}
                          </span>
                        )}
                        {st && st.tokens && (
                          <span className="agent-tokens">{st.tokens} tokens</span>
                        )}
                        {agent.agent_type === "llm" && (
                          <div className="agent-tools-row">
                            {agent.allowed_tools.map((tool) => (
                              <span key={tool} className="agent-tool-tag">{tool}</span>
                            ))}
                            {agent.enable_mcp && (
                              <span className="agent-tool-tag mcp">MCP</span>
                            )}
                            {agent.model && (
                              <span className="agent-tool-tag model">{agent.model}</span>
                            )}
                            {agent.file && (
                              <span className="agent-tool-tag file">{agent.file}</span>
                            )}
                          </div>
                        )}
                        {(() => {
                          const transcript = transcriptByAgent.get(agent.id);
                          if (!transcript) return null;
                          const running = transcript.status === "running";
                          // `conversationToggles` is latched to `true` for a
                          // task seen running (effect above), so a settled run
                          // keeps its answer on screen; `?? running` only fills
                          // the one render before that latch lands.
                          const expanded =
                            conversationToggles[transcript.task_id] ?? running;
                          const tail = transcript.entries.slice(
                            -CONVERSATION_VISIBLE_ENTRIES,
                          );
                          const bodyId = `agent-conversation-${transcript.task_id}`;
                          return (
                            // Clicks inside the block must never toggle the agent.
                            <div
                              className="agent-conversation-block"
                              onClick={(e) => e.stopPropagation()}
                            >
                              <button
                                type="button"
                                className="agent-conversation-toggle"
                                aria-expanded={expanded}
                                aria-controls={bodyId}
                                onClick={() =>
                                  setConversationToggles((prev) => ({
                                    ...prev,
                                    [transcript.task_id]: !expanded,
                                  }))
                                }
                              >
                                <span className="section-toggle-chevron">
                                  <FontAwesomeIcon
                                    icon={expanded ? faChevronUp : faChevronDown}
                                  />
                                </span>
                                <span>{t("agents.conversation")}</span>
                                {running && (
                                  <span className="agent-conversation-live" aria-hidden="true" />
                                )}
                                <span className="agent-conversation-count">
                                  {transcript.entries.length}
                                </span>
                              </button>
                              {expanded && (
                                <div className="agent-conversation" id={bodyId}>
                                  {transcript.prompt && (
                                    <div className="agent-conversation-prompt">
                                      <span className="agent-conversation-kind">
                                        {t("agents.conversationBrief")}
                                      </span>
                                      {transcript.prompt}
                                    </div>
                                  )}
                                  {tail.length === 0 && (
                                    <div className="agent-conversation-empty">
                                      {running
                                        ? t("agents.conversationEmpty")
                                        : t("agents.conversationSettled")}
                                    </div>
                                  )}
                                  {tail.map((entry, index) => (
                                    <div
                                      key={index}
                                      className={`agent-conversation-entry ${entry.kind}`}
                                    >
                                      {entry.kind !== "text" && (
                                        <span className="agent-conversation-kind">
                                          {entry.kind === "reasoning"
                                            ? t("agents.conversationThinking")
                                            : t("agents.conversationTool")}
                                        </span>
                                      )}
                                      <span className="agent-conversation-text">
                                        {entry.text}
                                      </span>
                                    </div>
                                  ))}
                                  {running && (
                                    <span
                                      className="agent-conversation-caret"
                                      aria-hidden="true"
                                    />
                                  )}
                                </div>
                              )}
                            </div>
                          );
                        })()}
                        {(() => {
                          const view = agentThreads[agent.id];
                          const open = Boolean(threadToggles[agent.id]);
                          const loading = Boolean(threadLoading[agent.id]);
                          const bodyId = `agent-thread-${agent.id}`;
                          return (
                            <div
                              className="agent-conversation-block"
                              onClick={(e) => e.stopPropagation()}
                            >
                              <button
                                type="button"
                                className="agent-conversation-toggle"
                                aria-expanded={open}
                                aria-controls={bodyId}
                                onClick={() => toggleAgentThread(agent.id)}
                              >
                                <span className="section-toggle-chevron">
                                  <FontAwesomeIcon
                                    icon={open ? faChevronUp : faChevronDown}
                                  />
                                </span>
                                <span>{t("agents.thread")}</span>
                                {loading && (
                                  <span
                                    className="agent-conversation-live"
                                    aria-hidden="true"
                                  />
                                )}
                                <span className="agent-conversation-count">
                                  {view ? view.total : "–"}
                                </span>
                              </button>
                              {open && (
                                <div className="agent-conversation" id={bodyId}>
                                  <AgentThreadLog view={view} loading={loading} />
                                </div>
                              )}
                            </div>
                          );
                        })()}
                      </div>
                    </div>
                  );
                })}
              </div>
            ))}
          </div>

          <div className="agents-footer">
            <button
              className="btn-primary"
              onClick={() => {
                setContextEdit(null);
                setDraft(toDraft(emptyAgent()));
              }}
            >
              {t("agents.newAgent")}
            </button>
            <button
              type="button"
              className="btn-secondary agents-import-btn"
              onClick={() => setImportOpen(true)}
            >
              {t("repoImport.open")}
            </button>
            {/* The missions monitor is a view on *this chat's* sub-agent runs,
                so its trigger sits beside the create button — the automation
                surface lives where the agents do, not behind Settings. */}
            {sessionId && (
              <button
                type="button"
                className="btn-secondary agents-missions-btn"
                onClick={() => setMissionsOpen(true)}
                title={t("agents.missionsHint")}
                aria-label={t("agents.missionsAria")}
              >
                <FontAwesomeIcon icon={faListCheck} />
                <span>{t("agents.missions")}</span>
              </button>
            )}
          </div>
        </>
      )}

      {missionsOpen && sessionId && (
        <Portal>
          <div
            className="mission-monitor-overlay"
            role="dialog"
            aria-modal="true"
            aria-label={t("agents.missionsAria")}
          >
            <div className="mission-monitor-modal">
              <AgentMissionPanel sessionId={sessionId} onClose={() => setMissionsOpen(false)} />
            </div>
          </div>
        </Portal>
      )}

      {roomBusId && sessionId && (
        <Portal>
          <div
            className="mission-monitor-overlay"
            role="dialog"
            aria-modal="true"
            aria-label={t("room.title")}
          >
            <div className="mission-monitor-modal">
              <AgentRoomPanel
                sessionId={sessionId}
                busId={roomBusId}
                agents={agents}
                onClose={() => setRoomBusId(null)}
              />
            </div>
          </div>
        </Portal>
      )}
    </>
  );
}
