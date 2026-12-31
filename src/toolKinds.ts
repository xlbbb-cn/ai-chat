/**
 * The tool row's own vocabulary: which kind a call belongs to, the glyph that
 * kind draws, and the state predicate both the row and the group header share.
 *
 * Two channels, because a tool row answers two different questions:
 *
 * - **kind** — *what ran* (a read, a write, a lookup, a process, the
 *   assistant's own knowledge store, its plan, a sub-agent, something outside
 *   the workspace). Static, so a column of rows can be scanned at a glance and
 *   colour-coded; it is the glyph plus `--c-kind-*` (see `docs/agents/interface-design.md`).
 * - **state** — *how it ended*. Dynamic, so it stays a small mark on the right
 *   and keeps the semantic tokens.
 *
 * Nine kinds, six hues: a hue groups the family, the glyph names the tool. That
 * is a measured limit, not a preference — seven hues on this project's card
 * fills land at OKLab ΔE 0.04, which is one colour at 12px (the reasoning and
 * the numbers live in `docs/tool-call-icons-plan.md` §2.2). Adding a kind means
 * re-running `kind-ink-check.py` first.
 *
 * No React and no CSS imports here: this is a lookup table, so it can be tested
 * (and reasoned about) without rendering anything.
 */
import type { IconDefinition } from "./icons";
import {
  faBookOpen,
  faBrain,
  faCalculator,
  faCircle,
  faCodeBranch,
  faFileArrowDown,
  faFileLines,
  faFilePen,
  faFolderOpen,
  faListCheck,
  faMagnifyingGlass,
  faPenToSquare,
  faPlug,
  faRobot,
  faScrewdriverWrench,
  faScroll,
  faStopwatch,
  faTerminal,
  faTrash,
  faWandMagicSparkles,
} from "./icons";
import type { MessageKey } from "./i18n";
import type { ToolCallEntry, ToolCallStatus } from "./types";

export type ToolKindId =
  | "read"
  | "write"
  | "search"
  | "exec"
  | "knowledge"
  | "plan"
  | "agent"
  | "external"
  | "other";

export interface ToolKind {
  kind: ToolKindId;
  icon: IconDefinition;
}

/**
 * `file_actions` is one tool that is a read or a write depending on `action`:
 * the pair `(tool, action)` is what picks the glyph, and a read and a write
 * carry different hues. Same read-only split as `tools/batch.rs`
 * (`READ_ONLY_FILE_ACTIONS`) — a listing and a diff read, a patch and a delete
 * write.
 */
const FILE_ACTION_KINDS: Record<string, ToolKind> = {
  read: { kind: "read", icon: faFileLines },
  list: { kind: "read", icon: faFolderOpen },
  diff: { kind: "read", icon: faCodeBranch },
  search: { kind: "search", icon: faMagnifyingGlass },
  write: { kind: "write", icon: faFilePen },
  patch: { kind: "write", icon: faPenToSquare },
  delete: { kind: "write", icon: faTrash },
  rename: { kind: "write", icon: faFileArrowDown },
  move: { kind: "write", icon: faFileArrowDown },
  mkdir: { kind: "write", icon: faFolderOpen },
};

/** A `file_actions` call whose action is missing or unknown: read is the safe
 *  reading (it claims no mutation that did not happen). */
const FILE_ACTIONS_DEFAULT: ToolKind = { kind: "read", icon: faFileLines };

const AGENT_KIND: ToolKind = { kind: "agent", icon: faRobot };
const EXTERNAL_KIND: ToolKind = { kind: "external", icon: faPlug };
const OTHER_KIND: ToolKind = { kind: "other", icon: faCircle };

/**
 * Explicit tool names. Everything here is a tool the app itself provides; an
 * unknown name falls through to `PREFIX_KINDS` and then to `other`, so a tool
 * added later still gets a row — never a blank or a crash.
 */
const TOOL_KINDS: Record<string, ToolKind> = {
  file_actions: FILE_ACTIONS_DEFAULT,
  // Observation, not mutation: the peer feed is one more way to read the
  // workspace, so it wears the read hue and keeps the search glass. Its
  // `send` action is the exception — see `toolKind`.
  session_activity: { kind: "read", icon: faMagnifyingGlass },
  // The verbatim record behind a compressed summary: reading it back is a read.
  history_recall: { kind: "read", icon: faMagnifyingGlass },
  run_shell: { kind: "exec", icon: faTerminal },
  serve: { kind: "exec", icon: faTerminal },
  background_task: { kind: "exec", icon: faTerminal },
  memory: { kind: "knowledge", icon: faBrain },
  use_skill: { kind: "knowledge", icon: faWandMagicSparkles },
  skill_read: { kind: "knowledge", icon: faBookOpen },
  skill_merge: { kind: "knowledge", icon: faScroll },
  todos: { kind: "plan", icon: faListCheck },
  // Plan mode's plan file: reading/writing the plan is the plan family.
  plan: { kind: "plan", icon: faListCheck },
  // Research mode's report file: the written deliverable, one scroll of findings.
  research: { kind: "plan", icon: faScroll },
  // The Tools panel still toggles the timer family under its umbrella id.
  timer: { kind: "plan", icon: faStopwatch },
  timer_set: { kind: "plan", icon: faStopwatch },
  timer_list: { kind: "plan", icon: faStopwatch },
  timer_cancel: { kind: "plan", icon: faStopwatch },
  calculator: { kind: "plan", icon: faCalculator },
  call_subagent: AGENT_KIND,
  add_task: AGENT_KIND,
  update_task_status: AGENT_KIND,
  get_active_tasks: AGENT_KIND,
  mark_mission_accomplished: AGENT_KIND,
  agent_admin: AGENT_KIND,
  mcp_self: EXTERNAL_KIND,
  plugin: { kind: "external", icon: faScrewdriverWrench },
};

/**
 * An MCP tool's advertised name: `f_<8 hex server hash>_<tool>` (`mcp.rs`).
 * Matching the hash segment, not a bare `f_`, keeps an ordinary tool whose
 * name happens to start with `f_` out of the MCP family. The `mcp_<hash>_`
 * spelling is the pre-shortening form: rows already written to the
 * interaction log must keep their MCP tag when the Monitor replays them.
 */
const MCP_TOOL_NAME = /^(?:f_[0-9a-f]{8}|mcp_[0-9a-f]{1,16})_/;

/**
 * Family prefixes for the families whose name shape is open-ended.
 */
const PREFIX_KINDS: [prefix: string, kind: ToolKind][] = [
  ["plugin_", { kind: "external", icon: faScrewdriverWrench }],
  ["todo_", { kind: "plan", icon: faListCheck }],
  ["memory_", { kind: "knowledge", icon: faBrain }],
];

/**
 * The kind of one row.
 *
 * A sub-agent / planner row is an `agent` whatever else it carries: its row
 * reports a task, and the tool it happens to be running right now belongs on
 * the activity line, not on the glyph (which must not flicker every round).
 */
export function toolKind(
  tool?: string,
  action?: string,
  rowKind?: ToolCallEntry["kind"],
): ToolKind {
  if (rowKind === "agent" || rowKind === "planner") return AGENT_KIND;
  const name = (tool ?? "").trim();
  if (!name) return OTHER_KIND;
  if (name === "file_actions") {
    const byAction = action ? FILE_ACTION_KINDS[action.trim()] : undefined;
    return byAction ?? FILE_ACTIONS_DEFAULT;
  }
  // `session_activity` reads by default; its one action that reaches another
  // conversation (`send`) wears the agent hue — work handed to someone else.
  if (name === "session_activity" && action?.trim() === "send") return AGENT_KIND;
  const exact = TOOL_KINDS[name];
  if (exact) return exact;
  if (MCP_TOOL_NAME.test(name)) return EXTERNAL_KIND;
  for (const [prefix, kind] of PREFIX_KINDS) {
    if (name.startsWith(prefix)) return kind;
  }
  return OTHER_KIND;
}

/** The kind's name, for the `[kind]` slot and the icon's tooltip. */
export function toolKindLabelKey(kind: ToolKindId): MessageKey {
  switch (kind) {
    case "read":
      return "toolGroup.kind.read";
    case "write":
      return "toolGroup.kind.write";
    case "search":
      return "toolGroup.kind.search";
    case "exec":
      return "toolGroup.kind.exec";
    case "knowledge":
      return "toolGroup.kind.knowledge";
    case "plan":
      return "toolGroup.kind.plan";
    case "agent":
      return "toolGroup.kind.agent";
    case "external":
      return "toolGroup.kind.external";
    default:
      return "toolGroup.kind.other";
  }
}

/**
 * Whether a row is still in flight.
 *
 * `queued` and `waiting` count: a call waiting behind its concurrent siblings
 * or for an approval is neither finished nor a failure, and every place that
 * used to ask `status === "running"` (the group's live timer, settling the
 * sibling rows of a new turn, the toolbar's running flag) means "not settled
 * yet". Keeping the predicate in one place is the only way that stays true.
 */
export function isActiveStatus(status: ToolCallStatus): boolean {
  return status === "queued" || status === "waiting" || status === "running";
}

/**
 * How a step that is still in flight settles when its turn ends.
 *
 * `queued` never started, so it is `skipped` however the turn ended — the old
 * four-state model turned those into "done", which claimed work that never ran.
 * A `running` / `waiting` call follows the turn: `done` when the answer
 * arrived, `error` when the turn failed, `cancelled` when the user stopped it. A
 * sub-agent row is always `skipped`: Stop tore its task down, which is neither
 * its own success nor its own failure.
 *
 * Lives here rather than in `App.tsx` because the background driver settles its
 * own rows and must agree with the foreground on every one of those rules.
 */
export function settleInFlight(
  entry: ToolCallEntry,
  ending: "done" | "error" | "cancelled",
): ToolCallEntry {
  if (!isActiveStatus(entry.status)) return entry;
  if (entry.kind === "agent") return { ...entry, status: "skipped", thinking: undefined };
  if (entry.status === "queued") return { ...entry, status: "skipped" };
  return { ...entry, status: ending };
}
