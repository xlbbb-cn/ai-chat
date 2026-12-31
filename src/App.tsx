import { useState, useRef, useEffect, useLayoutEffect, useCallback, useMemo, lazy, Suspense, startTransition } from "react";
import { AnimatePresence, motion, useReducedMotion } from "framer-motion";
import { listen, type UnlistenFn } from "./api/events";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { chatCompletion, checkUpdate, getConfig, getSkillsStatus, getAgentOrchestration, injectUserMessage, listMcpServers, listSubAgents, listAgentMentions, saveSkillsStatus, saveConfig, saveHistory, stopChatCompletion, getSessionModel, confirmCommand, saveMarkdownFile, deleteMessage, deleteMessagesAfter, forkSession, filterExistingSkills, listTimers, cancelTimer, getSleepLockState, listBackgroundTasks, cancelBackgroundTask, listWorkspaceFiles, listSkills, startEvolutionMaintenance, stopEvolutionMaintenance, getEvolutionMaintenanceState, onEvolutionMaintenanceState, savePastedFile, importWorkspacePaths, showNotifyCard, onNotifyOpenSession, onPluginUi, todoAskReply, getPendingTodoAsks, getPendingConfirms, readChatBackground, listActiveTurns, listSessionActivity, getTurnSnapshot, requestTurnStopSummary, loadSessionMessages, loadSessionMessagePage, getActiveTodoList, newTurnId, listWorkspaceDirs, createWorkspaceFolder, getSessionSubWorkspace, getSessionEmbeddedRoles, listPlugins, onPluginState, openWebTarget, openWorkspaceTarget, getPlan, getSessionPlanMode, setSessionPlanMode, planSaveEdit, getResearch, getSessionResearchMode, setSessionResearchMode } from "./api";
import type { SessionActivityView } from "./api";
import { getReviewQueueCount } from "./api/evolution";
import type {
  EmbeddedRole,
  PlanUpdated,
  PlanView,
  ResearchUpdated,
  ResearchView,
} from "./types";
import type { PlanSubmitResult } from "./components/PlanReviewModal";
import type { RichMarkdownEditorHandle } from "./components/RichMarkdownEditor";
import { applyChatBackground, applyGlassEffect, applyTheme } from "./utils/theme";
import { shouldCreateNewSessionForVoice } from "./utils/voiceDictation";
import { isStartupMaintenanceBusy, useStartupVeil } from "./hooks/useStartupVeil";
import { useMentionPopup } from "./hooks/useMentionPopup";
import { useRabbitIdle } from "./hooks/useRabbitIdle";
import { recordsToMessages } from "./historyRows";
import {
  TRANSCRIPT_EDGE_PX,
  TRANSCRIPT_PAGE_ROWS,
  mergeTranscriptTail,
} from "./utils/transcriptPage";
import { pickTurnSettings, type TurnSettings } from "./turnSettings";
import { createTurnStreamCoalescer } from "./utils/turnFlush";
import { hasPendingWindowHydration } from "./utils/replyWindow";

import { ChatMessageBoundary } from "./components/ChatMessageBoundary";
import { stripControlMarkers, stripTrailingControlMarkers } from "./turnMarkers";
import { isActiveStatus, settleInFlight } from "./toolKinds";
import { notifyTitle, settleToolCalls, shouldPersistPartial } from "./turnSettle";
import { BackgroundTurnDriver } from "./backgroundTurns";
import {
  dropGate,
  gatesBySession,
  gateKey,
  mergeRunningSessions,
  pruneStoppedTurns,
  putGate,
  type RunningSession,
} from "./turnBookkeeping";
import { configurePacing } from "./pacing";
import {
  INITIATIVE_RULES,
  decide,
  humanGap,
  loadInitiativeState,
  noteSpoke,
  noteUserSpoke,
  saveInitiativeState,
  type InitiativeDecision,
  type InitiativeInput,
  type InitiativeState,
} from "./initiative";
import { ResumeStrip } from "./components/ResumeStrip";
import { TurnContextStrip } from "./components/TurnContextStrip";
import { ConfirmGate } from "./components/ConfirmGate";
import { TodoAskPanel } from "./components/TodoAskPanel";
import { Dropdown } from "./components/Dropdown";
import { ModelSelect } from "./components/ModelSelect";
import { Portal } from "./components/Portal";
import { SidebarPanel } from "./components/SidebarPanel";
import { InspectorPanel } from "./components/InspectorPanel";
import { TitleBar } from "./components/TitleBar";
import { VoiceInputBar } from "./components/VoiceInputBar";
import { Toolbar } from "./components/Toolbar";
import { PluginPageModal } from "./components/PluginPageModal";
import { ChatNotice } from "./components/ChatNotice";
import { RabbitFace } from "./components/RabbitFace";
import { isSidebarPanel, runPluginUi } from "./uiBridge";
import {
  runPluginMenuAction,
  visiblePluginMenus,
  type PluginMenuHost,
} from "./pluginMenus";
import type {
  ChatNoticeAction,
  ChatNoticeState,
  ChatNoticeTone,
} from "./components/ChatNotice";
import { StartScreen } from "./components/StartScreen";
import { FileMentionPopup } from "./components/FileMentionPopup";
import { StopConfirm } from "./components/StopConfirm";
import { SlashMentionPopup } from "./components/SlashMentionPopup";
import { SubWorkspacePopup } from "./components/SubWorkspacePopup";
import type {
  AppConfig,
  Message,
  AgentTaskEvent,
  AgentSelectionEvent,
  AgentTaskTokenEvent,
  AgentTaskToolEvent,
  AgentTaskReasoningEvent,
  AgentMbusMessageEvent,
  AgentPlannerStateEvent,
  AgentPlannerActionEvent,
  ChatInjection,
  ToolCallEntry,
  ToolCallOutcome,
  ToolCallStatus,
  MessageContent,
  ModelMetadata,
  Palette,
  SkillsStatus,
  SleepLockState,
  ThemeMode,
  TimerEntry,
  BackgroundTaskState,
  TurnUsageMeta,
  EvolutionMaintenancePhase,
  UpdateInfo,
  WorkspaceFileEntry,
  TodoAskRequest,
  TodoAskAnswer,
  TodoListSummary,
  ConfirmRequest,
  NotifyAction,
  AgentTranscriptEntry,
  AgentTranscriptTask,
  PluginMenuAction,
  PluginView,
} from "./types";
import { askCard, confirmCard } from "./notifyGate";
import type { GateCard } from "./notifyGate";
import { convertibleUnit, extensionOf } from "./attachments";
import {
  activeMentionQuery,
  isMentionExpressible,
  mentionUnitKey,
  pathOnlyMentions,
  refreshConvertibleExtensions,
  resolveFileMentions,
  scoreWorkspaceFile,
} from "./fileMention";
import type { MentionProgress, MentionResolution } from "./fileMention";
import { partsForContent } from "./messageParts";
import {
  canonicalTmpMentions,
  insertMentionTokens,
  mentionTokenForPath,
  partitionByModelSupport,
  preparePastedFiles,
} from "./composerFiles";
import { activeSlashQuery, skillTokensIn, toSkillOptions } from "./slashMention";
import { capabilityOptions } from "./composerCapabilities";
import type { CapabilityCatalog, CapabilityOption } from "./composerCapabilities";
import { builtinSlashCommandOf, isBuiltinCommandName } from "./slashCommands";
import { hasAgentToken, placeAgentToken } from "./agentMention";
import type { AgentMentionOption } from "./agentMention";
import {
  activeSubWorkspaceQuery,
  firstSubWorkspaceToken,
  hasSubWorkspaceToken,
  isSubWorkspaceQueryValid,
  rankSubWorkspaceOptions,
  stripSubWorkspaceTokens,
  subWorkspaceTokenInsertion,
} from "./subWorkspaceMention";
import type { SubWorkspaceOption } from "./subWorkspaceMention";
import { composerContextValues, hasComposerContext } from "./composerStatus";
import { isGenerationStopped, normalizeLocale, t, useI18n } from "./i18n";
import { formatCountdown, formatFireAt } from "./utils/time";
import { reasoningDepthSupport } from "./utils/modelMetadata";
import { playSound } from "./utils/sounds";
import { exportHtmlAsPdf } from "./utils/pdfExport";
import { preloadKatex } from "./utils/markdownMath";
import { contentToText } from "./utils/messageMarkdown";
import {
  clampInspectorWidth,
  readInspectorWidth,
  saveInspectorWidth,
} from "./utils/inspectorWidth";
import {
  FontAwesomeIcon,
  faBrain,
  faPaperclip,
  faPenToSquare,
  faPrint,
  faSpinner,
  faStopwatch,
  faXmark,
} from "./icons";
import "./App.css";

type Sidebar = "settings" | "skills" | "history" | "tools" | "mcp" | "agents" | null;

/* ------------------------------------------------------------------------- */
/* Sub-agent transcript (agents side panel)                                   */
/* ------------------------------------------------------------------------- */

/** Bounds: newest tasks kept in the panel, lines and characters per task. */
const TRANSCRIPT_MAX_TASKS = 12;
const TRANSCRIPT_MAX_ENTRIES = 60;
const TRANSCRIPT_MAX_CHARS = 20_000;
/** One entry (an answer or thinking burst) stops growing at this length. */
const TRANSCRIPT_ENTRY_MAX_CHARS = 4_000;

/**
 * How long the page-anchor follow watches the anchored row after a prepend
 * (see `startPrependFollow`): at most this many frames, and it ends early once
 * layout has been still for a few frames with no windowed hydration queued
 * (`utils/replyWindow.ts`). At 60 fps the cap is ~1.5 s — the frames in which
 * the prepended page's slots are hydrated.
 */
const PREPEND_FOLLOW_MAX_FRAMES = 90;
/** Frames of unchanged layout (and an empty hydrate queue) that end the follow. */
const PREPEND_FOLLOW_QUIET_FRAMES = 3;

/**
 * Append a streamed chunk to a task's transcript.
 *
 * Chunks of the same kind continue the last entry — a streamed answer reads as
 * one paragraph, not one node per token.
 */
function pushTranscriptEntry(
  entries: AgentTranscriptEntry[],
  kind: AgentTranscriptEntry["kind"],
  chunk: string
): AgentTranscriptEntry[] {
  if (!chunk) return entries;
  const last = entries[entries.length - 1];
  if (last && last.kind === kind && last.text.length < TRANSCRIPT_ENTRY_MAX_CHARS) {
    return [
      ...entries.slice(0, -1),
      { ...last, text: last.text + chunk, at: Date.now() },
    ];
  }
  return [...entries, { kind, text: chunk, at: Date.now() }];
}

/** Drop the oldest lines until the entry / character caps are met again. */
function trimTranscript(entries: AgentTranscriptEntry[]): AgentTranscriptEntry[] {
  let chars = entries.reduce((sum, entry) => sum + entry.text.length, 0);
  let from = 0;
  while (
    from < entries.length - 1 &&
    (entries.length - from > TRANSCRIPT_MAX_ENTRIES || chars > TRANSCRIPT_MAX_CHARS)
  ) {
    chars -= entries[from].text.length;
    from += 1;
  }
  return from === 0 ? entries : entries.slice(from);
}

/**
 * Startup timing: the first `applyConfigToUi` completes the boot's IPC half
 * (JS parse/execute is the `boot:main-entry` → `boot:app-mount` delta in
 * `main.tsx`'s mark). One `[startup]` console line reports the deltas, so a
 * slow launch can be split into webview/JS vs IPC without a profiler.
 * `applyConfigToUi` also runs on workspace switches and backup restores — the
 * marks and the report are guarded to the first call only.
 */
let startupReported = false;

/** The silent update probe waits this long after mount before it fires. */
const STARTUP_UPDATE_PROBE_DELAY_MS = 5000;

/**
 * Whether `selected_tools` offers the todo tool.
 *
 * The tools panel stores the id as `todo_list`; the backend also accepts the
 * legacy `todo` alias (`tools/schema.rs`), so both spellings count. The id set
 * decides whether the transcript draws the todo panel at all: with the tool off
 * no turn can touch the list, so showing it would mirror a plan nobody can
 * advance.
 */
function isTodoToolSelected(tools: string[] | undefined): boolean {
  return (tools ?? []).some((id) => id === "todo_list" || id === "todo");
}

function reportStartupTiming(): void {
  if (startupReported) return;
  startupReported = true;
  const entry = performance.getEntriesByName("boot:main-entry")[0];
  const mount = performance.getEntriesByName("boot:app-mount")[0];
  const config = performance.getEntriesByName("boot:config-loaded")[0];
  const ms = (mark?: PerformanceEntry) =>
    mark ? `${Math.round(mark.startTime)}ms` : "n/a";
  console.info(
    `[startup] module-entry ${ms(entry)}, app-mount ${ms(mount)}, config-loaded ${ms(config)}`,
  );
}

/**
 * The sidebar panels and the dialogs they live in are opened on demand, so
 * their chunks load when they are first shown instead of sitting in the eager
 * bundle the first frame waits on (`mermaid` / `three` / `elk` / `katex` are
 * already lazy chunks — this applies the same split to the panels).
 *
 * The transcript is split the same way and for the same reason: a launch starts
 * with no messages, and the renderer behind one reply is the heaviest thing the
 * frontend has — markdown-it, highlight.js with its language pack, KaTeX and
 * its stylesheet, the figure / mermaid card machinery and the print document
 * shell. None of it is needed before a message exists, so it lives in a chunk
 * that is warmed right after the first paint (`warmTranscriptChunk` below) and
 * fetched on demand if a message arrives first. `ToolCallGroup` rides along
 * with it; `ChatMessageBoundary` cannot (it has to be mounted before the chunk
 * arrives), so it is its own module with two shared rules in `App.css`.
 *
 * `RichMarkdownEditor` is the Markdown editor's body (titlebar `⋯` menu) —
 * the same single-pane editor the plan review overlay mounts. The mention
 * popups stay eager: they must open inside a keystroke. The fallback is
 * `null` — each container paints its own shell, so no invented loading UI
 * (docs/agents/interface-design.md).
 */
const SettingsPanel = lazy(() =>
  import("./components/SettingsPanel").then((m) => ({ default: m.SettingsPanel })),
);
const SkillsPanel = lazy(() =>
  import("./components/SkillsPanel").then((m) => ({ default: m.SkillsPanel })),
);
const ToolsPanel = lazy(() =>
  import("./components/ToolsPanel").then((m) => ({ default: m.ToolsPanel })),
);
const McpPanel = lazy(() =>
  import("./components/McpPanel").then((m) => ({ default: m.McpPanel })),
);
const AgentsPanel = lazy(() =>
  import("./components/AgentsPanel").then((m) => ({ default: m.AgentsPanel })),
);
const HistoryPanel = lazy(() =>
  import("./components/HistoryPanel").then((m) => ({ default: m.HistoryPanel })),
);
const UpdatePanel = lazy(() =>
  import("./components/UpdatePanel").then((m) => ({ default: m.UpdatePanel })),
);
const PluginManagerModal = lazy(() =>
  import("./components/PluginManagerModal").then((m) => ({ default: m.PluginManagerModal })),
);
const RichMarkdownEditor = lazy(() =>
  import("./components/RichMarkdownEditor").then((m) => ({ default: m.RichMarkdownEditor })),
);
const ChatMessage = lazy(() =>
  import("./components/ChatMessage").then((m) => ({ default: m.ChatMessage })),
);
const ToolCallGroup = lazy(() =>
  import("./components/ToolCallGroup").then((m) => ({ default: m.ToolCallGroup })),
);
const PlanReviewModal = lazy(() =>
  import("./components/PlanReviewModal").then((m) => ({ default: m.PlanReviewModal })),
);
const ResearchReportModal = lazy(() =>
  import("./components/ResearchReportModal").then((m) => ({
    default: m.ResearchReportModal,
  })),
);

/**
 * Start fetching the transcript chunks. The idle warm-up below and the
 * composer's first focus both call it, so a message typed immediately after
 * launch does not suspend the transcript (and a warm chunk is never requested
 * twice).
 */
let transcriptChunkRequested = false;

function requestTranscriptChunk(): void {
  if (transcriptChunkRequested) return;
  transcriptChunkRequested = true;
  void import("./components/ChatMessage");
  void import("./components/ToolCallGroup");
}

/**
 * Fetch the transcript chunks while the window is idle.
 *
 * An empty start never needs them before it paints, which is why they are not
 * in the boot bundle — but the first message should not wait for a chunk round
 * trip either. The idle callback keeps this off the first frame; the timeout
 * guarantees it happens even when the app never goes fully idle.
 */
function warmTranscriptChunk(): () => void {
  let cancelled = false;
  const warm = () => {
    if (cancelled) return;
    requestTranscriptChunk();
  };
  if (typeof window.requestIdleCallback === "function") {
    const handle = window.requestIdleCallback(warm, { timeout: 3000 });
    return () => {
      cancelled = true;
      window.cancelIdleCallback(handle);
    };
  }
  const timer = window.setTimeout(warm, 1200);
  return () => {
    cancelled = true;
    window.clearTimeout(timer);
  };
}

/**
 * Glyphs shown in the napping face's speech bubble. Kept as plain Unicode so
 * the ticker needs no image asset and inherits the current text colour. A new
 * random sequence is generated every time the maintenance pass starts, so the
 * "dream" never looks like the same loop twice.
 */
const DREAM_GLYPHS = "·✦✧⋆﹡※∞∑≈◇○●□■△▽☆★☾☽⌁⌘⊹⋰".split("");

function makeDreamGlyphs(count = 18): string[] {
  return Array.from(
    { length: count },
    () => DREAM_GLYPHS[Math.floor(Math.random() * DREAM_GLYPHS.length)],
  );
}

/** Status-line label for each maintenance phase (see `EvolutionMaintenancePhase`). */
const DREAM_PHASE_KEYS = {
  inventory: "app.dream.phase.inventory",
  files: "app.dream.phase.files",
  skills: "app.dream.phase.skills",
  memory: "app.dream.phase.memory",
  wrap_up: "app.dream.phase.wrap_up",
} as const;

/**
 * Empty-state feature tips, rotated at random while the chat is idle so the
 * home page quietly teaches the parts of the app a new user may not discover.
 * Keys must exist in the message catalogue (en.ts is the type source).
 */
const EMPTY_TIP_KEYS = [
  "app.tip.organizeMemory",
  "app.tip.skills",
  "app.tip.subAgents",
  "app.tip.fileMentions",
  "app.tip.figures",
  "app.tip.maintenance",
  "app.tip.backup",
  "app.tip.createSkill",
  "app.tip.mcpSetup",
  "app.tip.subAgentCreate",
  "app.tip.scriptLibrary",
  "app.tip.modelDepth",
  "app.tip.workspaceSwitch",
  "app.tip.timerBackground",
] as const;

/** How long one empty-state tip stays on screen before the next random one. */
const EMPTY_TIP_INTERVAL_MS = 7000;
/** Wait for the downward slide-out to finish before swapping in the next tip. */
const EMPTY_TIP_SWAP_MS = 340;

// ─── Desktop notification card & sound effects ──────────────────────────────

/**
 * `true` when an error text reads as "the user stopped this themselves" — a
 * turn the user cancelled must not raise a failure card. Covers the backend's
 * `cancelled by the user` wording and the frontend's "[Generation stopped]".
 */
function isCancelError(err: string): boolean {
  return /cancel|取消|generation stopped|已停止/i.test(err);
}

/**
 * Settle a chat turn the user may not be watching, in two channels, both
 * gated by the single "Allow notifications" switch (Settings → Run):
 *
 * - **Foreground** (`visibilityState === "visible"` and focused): no card —
 *   the transcript already carries the news. A failed turn cues with the
 *   *message* sound; a finished turn stays silent.
 * - **Background / minimized**: the desktop notification card carries the
 *   title and body (first reply line, or the error text) — the *session
 *   finished* sound under a success, the *message* sound under a failure.
 *
 * A cancelled turn notifies nothing — the user already knows they stopped it.
 *
 * Fire and forget: a card that fails (the card webview missing, a dead
 * window) must never touch the turn that produced it. The callers read the
 * Settings switch into an argument because a stream callback closes over
 * whatever ref state existed at its creation.
 *
 * `sessionId` is the conversation the settled turn belongs to: the card
 * carries it, and a click opens that conversation — the one the card is about,
 * not whichever happened to be open when the user came back.
 */
function notifyTurnSettled(
  ok: boolean,
  body: string,
  enabled: boolean,
  sessionId: string,
  /** The card's buttons — a failed turn's Retry. Empty: the plain toast. */
  actions?: NotifyAction[],
) {
  if (!enabled) return;
  if (!ok && isCancelError(body)) return;
  const hidden = document.visibilityState === "hidden" || !document.hasFocus();
  if (hidden) {
    playSound(ok ? "completed" : "info");
    const text = body.replace(/\s+/g, " ").trim().slice(0, 160);
    showNotifyCard(
      t(ok ? "app.notify.doneTitle" : "app.notify.errorTitle"),
      text,
      ok ? "done" : "error",
      sessionId,
      undefined,
      actions,
    ).catch(() => {});
  } else if (!ok) {
    playSound("info");
  }
}

/**
 * A timer that just fired, announced on the card when the app is in the
 * background — the same two-channel rule as `notifyTurnSettled`: with the
 * window in front of the user the timer bar in the input already carries the
 * countdown and the conversation resumes on screen, so nothing pops.
 *
 * The timer has *already* queued its resume prompt (the `timer-fired` listener
 * queues it before calling this): the card is the announcement, not a gate —
 * an unattended agent has to keep working whether or not the user is at the
 * desk. Its one button puts the same prompt back on the clock ten minutes out
 * (`snooze_timer`): the "I am busy, nudge me again later" an alarm needs.
 */
function notifyTimer(timer: TimerEntry, enabled: boolean) {
  if (!enabled) return;
  if (document.visibilityState !== "hidden" && document.hasFocus()) return;
  playSound("info");
  const title = timer.label ? `⏰ ${timer.label}` : t("app.notify.timerTitle");
  showNotifyCard(
    title,
    timer.message.replace(/\s+/g, " ").trim().slice(0, 160),
    "timer",
    timer.session_id || undefined,
    undefined,
    [{ id: `snooze:${timer.id}`, label: t("app.notify.snooze") }],
  ).catch(() => {});
}

/**
 * A turn blocked on the user — the `todos ask` question card or the risk
 * approval dialog. Same two-channel rule as `notifyTurnSettled`: when the
 * main window is not being watched the notification card carries the ask
 * (the *message* sound), when it is visible the in-app card is already on
 * screen and nothing plays. Fire and forget, like every card show.
 *
 * `sessionId` is the conversation the ask blocks: clicking the card opens it,
 * so the approval or the question form is on screen when the user arrives.
 *
 * `gate` makes the card answerable in place (`notifyGate.ts` decides which
 * asks qualify): the card shows the answers as buttons and the user can
 * unblock the turn without opening the window. Without it the card is the
 * click-to-open toast it has always been.
 */
function notifyTurnBlocked(
  title: string,
  body: string,
  kind: string,
  sessionId: string,
  enabled: boolean,
  /** `force`: the ask belongs to a conversation that is *not* on screen — the
   *  visible window shows nothing for it, so the card is the only alert even
   *  when the main window is focused. `card`: the gate it answers and the
   *  buttons it offers (`notifyGate.ts`). */
  options: { force?: boolean; card?: GateCard } = {},
) {
  if (!enabled) return;
  const { force = false, card } = options;
  if (!force && document.visibilityState !== "hidden" && document.hasFocus()) return;
  playSound("info");
  showNotifyCard(
    title,
    body.replace(/\s+/g, " ").trim().slice(0, 160),
    kind,
    sessionId,
    card?.gate,
    card?.actions,
  ).catch(() => {});
}

// Blocking gates and the reconcile merge decide in `./turnBookkeeping`, where
// a probe can check them without starting the app.

// ─── Delay timers ────────────────────────────────────────────────────────────

/**
 * The user turn a fired timer produces. The prefix makes an automatic resume
 * recognisable in the transcript (and to the model) instead of looking like
 * something the user typed.
 */
function timerPromptText(timer: TimerEntry): string {
  const label = timer.label?.trim();
  return label
    ? `[Timer fired: ${label}]\n${timer.message}`
    : `[Timer fired]\n${timer.message}`;
}

// ─── Attachment handling ─────────────────────────────────────────────────────

/** Persist a multimodal content payload as a single text column. */
function serializeContentForDb(content: MessageContent): string {
  if (typeof content === "string") return content;
  return JSON.stringify(content);
}

// The three helpers that used to build the wire context here
// (`loadedSkillsOfMessage`, `contextContent`, `hasContextContent`) now live in
// `src-tauri/src/turn_context.rs`: the turn's context is read from the stored
// transcript, so the bridge exists once, on the side that reads the rows.

/**
 * The action a failed turn offers in its notice. Resuming only makes sense when
 * the turn left something usable behind — an immediate rate limit with no
 * tokens has nothing to continue.
 */
function resumeAction(
  label: string,
  content: string,
  reasoning: string,
  toolCallCount: number,
  run: () => void,
): ChatNoticeAction | undefined {
  const resumable =
    content.trim() !== "" || reasoning.trim() !== "" || toolCallCount > 0;
  return resumable ? { label, run } : undefined;
}

interface AgentStatus {
  status: "idle" | "running" | "done" | "error";
  description?: string;
  summary?: string;
  error?: string;
  tokens?: number;
}

/** How long the `@file` popup trusts its cached workspace listing. */
const WORKSPACE_FILES_TTL_MS = 15_000;
/** Rows the `@file` popup shows at once — enough to be useful, short enough
 *  that arrow-key navigation stays predictable. */
const MENTION_MAX_ITEMS = 8;

/** Move a popup cursor by `delta` inside `size` rows, wrapping both ways. */
function wrapIndex(value: number, size: number): number {
  return ((value % size) + size) % size;
}

/** How long the `/` picker trusts its cached skill + sub-agent lists. */
const CAPABILITY_MENTIONS_TTL_MS = 15_000;
/** How long the `#` popup trusts its cached folder listing. */
const WORKSPACE_DIRS_TTL_MS = 15_000;

interface MarkdownEditPayload {
  path: string;
  content: string;
}

/** One auto-send prompt queued at a turn boundary: a fired timer's resume
 *  text or a mid-turn injection that never reached a request. `session_id` is
 *  the chat it belongs to, and the send never leaves that chat: the active one
 *  goes through the foreground, any other opens its own turn behind a driver. */
interface PendingAutoPrompt {
  text: string;
  session_id: string;
}

/**
 * How often one automatic resume is retried when nothing could be started for
 * it. The refusal is usually transient (another turn held the admission slot),
 * but a permanent one (no model configured) must not poke the endpoint for the
 * rest of the session: after these attempts the conversation keeps the error
 * row as the record and the prompt is dropped.
 */
const AUTO_RESUME_MAX_TRIES = 4;

/**
 * Sidebar entrance/exit spring — the one animation in the app that is not
 * `--t-dur` + `--t-ease`, because a 400px frosted panel has to settle with mass
 * instead of a fixed curve (Design System v1.0 §三). The travel is 20px, not the
 * panel's width: resizing a frosted panel re-samples its backdrop and reflows
 * every row on each frame, so the width stays fixed and the surface glides.
 * `prefers-reduced-motion` drops the whole thing to an instant swap.
 */
const SIDEBAR_SPRING = { type: "spring" as const, stiffness: 320, damping: 32 };
const SIDEBAR_SHOWN = { opacity: 1, x: 0, pointerEvents: "auto" as const };
const SIDEBAR_HIDDEN = { opacity: 0, x: -20, pointerEvents: "none" as const };
/**
 * The right dock enters the same way, from its own edge: one spring for both
 * docks, mirrored travel. Nothing else in the app uses framer-motion for a
 * surface swap, so the motion language stays single.
 */
const RIGHT_PANEL_HIDDEN = { opacity: 0, x: 20, pointerEvents: "none" as const };

/**
 * `agent_name → emoji` lookup for the transcript cards: a sub-agent card draws
 * the agent's own `emoji` (the same mark the agents panel shows) and falls back
 * to the robot glyph when the roster knows no emoji for that name.
 */
function agentEmojiByName(
  agents: Array<{ name: string; emoji?: string }>,
): Record<string, string> {
  const map: Record<string, string> = {};
  for (const agent of agents) {
    if (agent.name && agent.emoji) map[agent.name] = agent.emoji;
  }
  return map;
}

export default function App() {
  const { t, setLocale } = useI18n();
  /** Spring physics must be off when the OS asks for reduced motion. */
  const reducedMotion = useReducedMotion();
  const veil = useStartupVeil();
  const { gone: veilGone, leaving: veilLeaving, maintenancePhase } = veil;
  const [messages, setMessages] = useState<Message[]>([]);
  /**
   * Whether rows older than the mounted window exist in the database.
   *
   * `messages` is the loaded *window*, not the conversation: the newest page
   * plus whatever the reader has scrolled back through. It stopped having to be
   * the whole transcript when `chat_completion` began reading the context from
   * the database itself (`src-tauri/src/turn_context.rs`) — and mounting a long
   * conversation whole was what made opening one slow: a 200-turn history
   * measured ~382,000 DOM nodes and ~19 s of mounting, ~13 s of it blocking the
   * main thread.
   *
   * This flag is the page's own `has_more`. It answers the top edge, and it is
   * what keeps the top shade on while there is still something above.
   */
  const [hasEarlier, setHasEarlier] = useState(false);
  /**
   * The tool call the right-hand inspector dock shows.
   *
   * The click hands over the row's own entry and the message it was drawn in.
   * That snapshot matters for a transcript page: a digest row's real calls are
   * fetched inside the tool card (`loadRowToolCalls`) and never enter
   * `messages`, so the transcript alone cannot resolve them. While the call
   * *is* in the transcript — still running, or settling while the panel is
   * open — the live entry wins, so the panel updates in place instead of
   * freezing the state of the click.
   */
  const [inspector, setInspector] = useState<{
    callId: string;
    messageId: string;
    snapshot: ToolCallEntry;
  } | null>(null);
  const inspectedEntry = useMemo(() => {
    if (!inspector) return null;
    const { callId, messageId, snapshot } = inspector;
    if (callId) {
      const owner = messages.find((message) => message.id === messageId);
      const hit = owner?.tool_calls?.find((tc) => tc.task_id === callId);
      if (hit) return hit;
    }
    return snapshot;
  }, [inspector, messages]);
  /**
   * The right dock's width as a percentage of the message area (30–80).
   * Dragged from the dock's left edge and remembered in localStorage, so a
   * panel reopened later comes back the width it was left at.
   */
  const [inspectorWidth, setInspectorWidth] = useState(readInspectorWidth);
  const [input, setInput] = useState("");
  /**
   * The composer switches to its expanded, framed layout once the text wraps
   * past one visual line. The line count is measured at a fixed reference
   * width (see `measureComposer`), so the layout change cannot feed back into
   * the measurement and make the two states oscillate.
   */
  const [composerMultiline, setComposerMultiline] = useState(false);
  /**
   * The folder the `@` list currently offers files from: the `#` token in the
   * draft, else the session's frozen pin. A ref because the popup's loader
   * reads it when the list is fetched, not as a render dependency.
   */
  const subWorkspaceScopeRef = useRef("");
  // The composer popups (`@file`, `/` capabilities, `#folder`) share one
  // state machine — see `hooks/useMentionPopup.ts`. `start` is the index of
  // the trigger character; the whole token is replaced when an item is
  // accepted.
  const fileMentionListFailed = useCallback(
    (err: unknown) => setError(t("app.fileMention.listFailed", { error: String(err) })),
    [t],
  );
  const slashMentionListFailed = useCallback(
    (err: unknown) => setError(t("app.slashMention.listFailed", { error: String(err) })),
    [t],
  );
  const agentMentionListFailed = useCallback(
    (err: unknown) => setError(t("app.agentMention.listFailed", { error: String(err) })),
    [t],
  );
  const fileMention = useMentionPopup<WorkspaceFileEntry[]>({
    // The `@` list only offers files inside the conversation's `#`
    // sub-workspace (`subWorkspaceScopeRef`, kept in step below); the paths
    // stay workspace-relative, so a mention reads back unchanged.
    load: () => listWorkspaceFiles(subWorkspaceScopeRef.current || undefined),
    ttlMs: WORKSPACE_FILES_TTL_MS,
    detect: activeMentionQuery,
    blocked: () => streaming,
    onError: fileMentionListFailed,
  });
  const mentionState = fileMention.state;
  const setMentionState = fileMention.setState;
  const mentionIndex = fileMention.index;
  const setMentionIndex = fileMention.setIndex;
  const workspaceFiles = fileMention.options;
  const workspaceFilesLoading = fileMention.loading;
  /**
   * Load the `/` picker's catalog: the workspace's skills and the sub-agent
   * roster. A roster failure is reported but does not keep the skills away —
   * the two lists come from different stores.
   */
  const loadCapabilityCatalog = useCallback(async (): Promise<CapabilityCatalog> => {
    const skills = await listSkills();
    let agents: AgentMentionOption[] = [];
    try {
      agents = await listAgentMentions();
    } catch (err) {
      agentMentionListFailed(err);
    }
    return { skills: toSkillOptions(skills), agents };
  }, [agentMentionListFailed]);
  /**
   * Composer `/` capability picker: built-in commands (`tool`), workspace
   * skills (`skill`) and embeddable sub-agents (`agent`) in one list — the old
   * `+agent` popup merged into it.
   *
   * `embeddedAgents` holds the agents whose `+token` was accepted; their ids
   * travel with the first message only, because the backend freezes a
   * snapshot from then on.
   */
  const capabilityMention = useMentionPopup<CapabilityCatalog>({
    load: loadCapabilityCatalog,
    ttlMs: CAPABILITY_MENTIONS_TTL_MS,
    detect: activeSlashQuery,
    blocked: () => streaming,
    onError: slashMentionListFailed,
  });
  const slashState = capabilityMention.state;
  const setSlashState = capabilityMention.setState;
  const slashIndex = capabilityMention.index;
  const setSlashIndex = capabilityMention.setIndex;
  const capabilityCatalog = capabilityMention.options;
  const slashLoading = capabilityMention.loading;
  const invalidateCapabilityCatalog = capabilityMention.invalidate;
  const [embeddedAgents, setEmbeddedAgents] = useState<AgentMentionOption[]>([]);
  /**
   * Drop the pending agent selections. Called whenever the session changes
   * (new chat, history load, fork): a role belongs to the conversation it was
   * chosen for, never to the next one.
   */
  const resetEmbeddedAgents = useCallback(() => {
    setEmbeddedAgents([]);
  }, []);
  /**
   * The `#` sub-workspace this conversation is pinned to (workspace-relative),
   * or `""` for the whole workspace. A NEW conversation picks one in the
   * composer; a restored one reads it back from `session_meta.sub_workspace`,
   * where the first send froze it — it can never change afterwards.
   */
  const [pinnedSubWorkspace, setPinnedSubWorkspace] = useState("");
  /**
   * The `+agent` roles embedded into this conversation (the snapshot its first
   * send froze). The composer's status bar states them, so a reopened
   * conversation reads them back instead of keeping the composer's `+token`s.
   */
  const [sessionRoles, setSessionRoles] = useState<EmbeddedRole[]>([]);
  const subWorkspaceListFailed = useCallback(
    (err: unknown) => setError(t("app.subWorkspace.listFailed", { error: String(err) })),
    [t],
  );
  /**
   * Composer `#` popup: picks the folder a **new** conversation works in.
   * Blocked once the transcript has a reply or the session already carries a
   * frozen folder — the backend freezes it on the first send, so offering the
   * picker afterwards would promise a change it ignores.
   */
  const subWorkspace = useMentionPopup<SubWorkspaceOption[]>({
    load: listWorkspaceDirs,
    ttlMs: WORKSPACE_DIRS_TTL_MS,
    detect: activeSubWorkspaceQuery,
    blocked: () =>
      streaming ||
      backupExporting ||
      messages.length > 0 ||
      pinnedSubWorkspace !== "",
    onError: subWorkspaceListFailed,
  });
  const subWorkspaceState = subWorkspace.state;
  const setSubWorkspaceState = subWorkspace.setState;
  const subWorkspaceIndex = subWorkspace.index;
  const setSubWorkspaceIndex = subWorkspace.setIndex;
  const subWorkspaceOptions = subWorkspace.options;
  const subWorkspaceLoading = subWorkspace.loading;
  /** What the `@` list is scoped to right now: the draft's `#token`, else the pin. */
  const subWorkspaceScope = firstSubWorkspaceToken(input) || pinnedSubWorkspace;
  const invalidateWorkspaceFiles = fileMention.invalidate;
  useEffect(() => {
    subWorkspaceScopeRef.current = subWorkspaceScope;
    // The `@` list is scoped to that folder: a cached whole-workspace listing
    // must not outlive the change.
    invalidateWorkspaceFiles();
  }, [subWorkspaceScope, invalidateWorkspaceFiles]);
  const [streaming, setStreaming] = useState(false);
  /**
   * The empty-state smiley's silent maintenance pass. `running` is driven by
   * `evolution-maintenance-state` (and restored by `get_..._state` after a
   * webview reload); it never touches `messages` or `streaming`, so the empty
   * state stays on screen while the face naps.
   */
  const [selfEvolutionMode, setSelfEvolutionMode] = useState(false);
  /**
   * Settings → Advanced → Pin model. With it on the conversation's model is
   * frozen by its first turn, so the picker locks instead of offering a switch
   * that would re-read the whole transcript cold under the new model.
   */
  const [pinModel, setPinModel] = useState(false);
  const [dreamState, setDreamState] = useState<"idle" | "running">("idle");
  /** Pending review-queue turns (the empty-state caption under the face). */
  const [reviewPending, setReviewPending] = useState(0);
  const [dreamGlyphs, setDreamGlyphs] = useState<string[]>(() => makeDreamGlyphs());
  /** Live phase/round/tool count shown instead of the idle greeting. */
  const [dreamProgress, setDreamProgress] = useState<{
    phase: EvolutionMaintenancePhase;
    round: number;
    toolCalls: number;
  } | null>(null);
  /**
   * Final report of the last completed pass. It is shown in a clickable bubble
   * under the face until dismissed, so a finish is readable instead of being
   * swallowed by the empty state.
   */
  const [dreamResult, setDreamResult] = useState<string | null>(null);
  /** A terminal event already arrived; a late `get_state` must not revive it. */
  const dreamEventSeenRef = useRef(false);
  /**
   * Timestamp of the previous click while napping. Two clicks inside the
   * double-click window stop the pass; the first click after an idle start is
   * deliberately ignored, so double-clicking the hopping face starts the pass
   * instead of starting and immediately cancelling it.
   */
  const lastDreamClickRef = useRef(0);
  /** Index of the feature tip shown under the face, and its slide phase. */
  const [tipIndex, setTipIndex] = useState(() =>
    Math.floor(Math.random() * EMPTY_TIP_KEYS.length),
  );
  const [tipPhase, setTipPhase] = useState<"in" | "out">("in");
  const [sessionId, setSessionId] = useState<string>(() => crypto.randomUUID());
  // The inspector belongs to the conversation it was opened in: a session
  // switch (a new chat included — it mints a new id) closes it.
  useEffect(() => {
    setInspector(null);
  }, [sessionId]);
  /**
   * Start a fresh conversation: drop the transcript, the turn-scoped bars and
   * the `+agent` roles, and mint a new session id. Shared by the "新会话"
   * button and the workspace switch — both must land on the empty state. The
   * workspace switch additionally clears the draft and the pending timer
   * prompts, which reference the workspace being left.
   */
  const resetConversation = useCallback(() => {
    setMessages([]);
    setHasEarlier(false);
    setError(null);
    setUsage(null);
    setUsageReady(false);
    // Turn statistics belong to the conversation being left as well.
    turnStatsRef.current = null;
    setPendingRetryMessageId(null);
    setDreamResult(null);
    resetEmbeddedAgents();
    // A `#` sub-workspace belongs to the conversation it was chosen for.
    setPinnedSubWorkspace("");
    setSessionRoles([]);
    setSubWorkspaceState({ open: false, query: "", start: 0 });
    // Turn-scoped leftovers belong to the conversation being left: the backend
    // drops queued injections when the turn's window closes, and an auto
    // prompt must never fire inside the fresh session. (With `pendingAutoPrompts`
    // tagged by session this is belt and braces — a cleared list cannot wait
    // for a chat the user will never reopen.)
    pendingInjectionsRef.current = [];
    setPendingInjections([]);
    currentInjectionsRef.current = [];
    setPendingAutoPrompts([]);
    // Mint and publish the id in one step. The once-registered event listeners
    // read the active session from `sessionIdRef`, which otherwise only syncs
    // in an effect after the commit — an event landing in that window would
    // pass the session guard against the OLD id.
    const nextSessionId = crypto.randomUUID();
    // Per-session draft: a fresh conversation starts with an empty composer.
    // The text being replaced was already stored under the OLD session's key
    // by the render-sync, so switching back restores it.
    setInput("");
    composerDraftRef.current.set(nextSessionId, "");
    sessionIdRef.current = nextSessionId;
    setSessionId(nextSessionId);
  }, [resetEmbeddedAgents]);
  const [sidebar, setSidebar] = useState<Sidebar>(null);
  const [voiceMode, setVoiceMode] = useState(false);
  const voiceStartingRef = useRef(false);
  /**
   * `config.voice_input.enabled` — the Settings → Voice master switch. Off
   * hides the titlebar microphone entry (TitleBar renders it only while it
   * gets `onStartVoice`). Read once at startup; a Settings save refreshes it.
   */
  const [voiceInputEnabled, setVoiceInputEnabled] = useState(true);
  const [activeSkillIds, setActiveSkillIds] = useState<string[]>([]);
  /**
   * Per-workspace skill status (`<workspace>/.data/skills.status`): the
   * persisted enablement plus provenance. `activeSkillIds` is the *derived*
   * subset that actually resolves right now and is sent to the model — the
   * persisted selection is never pruned by a workspace switch.
   */
  const [skillStatus, setSkillStatus] = useState<SkillsStatus | null>(null);
  /** Gate: the status file is only written back after the first load. */
  const [skillStatusLoaded, setSkillStatusLoaded] = useState(false);
  /** Bumped after a workspace switch so HistoryPanel re-reads its DB. */
  const [historyRefreshKey, setHistoryRefreshKey] = useState(0);
  // Warnings and errors are transient notices, never transcript rows — see
  // `components/ChatNotice.tsx`. `setError` keeps its original call shape
  // (`setError(null)` clears) and takes an optional tone and action — the
  // failed turn's "continue" is only reachable through the notice, now that
  // the transcript carries no failure row. Every call bumps a nonce so a
  // repeated message restarts the dwell instead of reading as "no change" and
  // leaving a half-faded bar on screen.
  const [notice, setNotice] = useState<ChatNoticeState | null>(null);
  const noticeNonceRef = useRef(0);
  const setError = useCallback(
    (
      message: string | null,
      tone: ChatNoticeTone = "error",
      action?: ChatNoticeAction,
    ) => {
      if (!message) {
        setNotice(null);
        return;
      }
      noticeNonceRef.current += 1;
      setNotice({ text: message, tone, nonce: noticeNonceRef.current, action });
    },
    [],
  );
  const dismissNotice = useCallback(() => setNotice(null), []);
  // A failed turn reports itself from inside `sendMessage`, which is defined
  // before the resume action exists; the notice reads the action through this
  // ref so a click always runs the current one instead of a stale render's.
  const continueUnfinishedRef = useRef<() => void>(() => {});
  // The notification card's Retry button arrives as an event whose listener is
  // mounted once; it reads the current retry through this ref.
  const retryFailedTurnRef = useRef<() => void>(() => {});
  // The macOS menu bar item's right click asks for a new conversation
  // (`tray-new-chat`); its listener is mounted once, so it reads the current
  // `clearChat` through this ref instead of re-subscribing on every render.
  const newChatRef = useRef<() => void>(() => {});
  // Newest published release; shared by the startup banner and the update dialog.
  const [updateInfo, setUpdateInfo] = useState<UpdateInfo | null>(null);
  const [updatePanelOpen, setUpdatePanelOpen] = useState(false);
  const [updateBannerDismissed, setUpdateBannerDismissed] = useState(false);
  const [usage, setUsage] = useState<{
    prompt_tokens: number;
    completion_tokens: number;
    total_tokens?: number;
    max_tokens?: number;
    usage_ratio?: number;
    /** Cached prompt-prefix tokens of the current request (provider-reported). */
    cached_tokens?: number;
    /** Cached / prompt for the current request; absent when the endpoint
     *  does not report caching at all, so `0` stays distinguishable. */
    hit_ratio?: number;
  } | null>(null);
  /** True once `chat-usage` arrived for the request currently streaming. */
  const [usageReady, setUsageReady] = useState(false);
  /**
   * Turn-scoped token statistics for the reply footer. `usage` above is the
   * session-wide accumulator that feeds the composer band's context-usage
   * figures, so this turn's figures need their own slot: `beginTurnStats`
   * resets it when a turn starts and `settleTurnStats` hands the record to the
   * assistant row when the turn ends.
   */
  const turnStatsRef = useRef<{
    started_at: number;
    prompt: number;
    completion: number;
    total: number;
    cached: number;
    cache_reported: boolean;
    /** Thinking phase summed over the turn's requests (`chat-usage`). */
    reasoning_ms: number;
    /** True once any request of the turn reported a thinking phase. */
    reasoning_reported: boolean;
  } | null>(null);
  const beginTurnStats = useCallback(() => {
    turnStatsRef.current = {
      started_at: Date.now(),
      prompt: 0,
      completion: 0,
      total: 0,
      cached: 0,
      cache_reported: false,
      reasoning_ms: 0,
      reasoning_reported: false,
    };
  }, []);
  /**
   * Close the turn's statistics. `undefined` when the provider never reported
   * usage: a turn must not invent "0 tokens" for an endpoint without usage
   * feedback, and the footer stays hidden instead.
   */
  const settleTurnStats = useCallback((): TurnUsageMeta | undefined => {
    const stats = turnStatsRef.current;
    turnStatsRef.current = null;
    if (!stats || stats.prompt + stats.completion <= 0) return undefined;
    const meta: TurnUsageMeta = {
      duration_ms: Math.max(0, Date.now() - stats.started_at),
      prompt_tokens: stats.prompt,
      completion_tokens: stats.completion,
      total_tokens: stats.total,
    };
    // Cache figures only exist when at least one request of the turn
    // reported a cache dialect; a reported zero stays a real zero.
    if (stats.cache_reported && stats.prompt > 0) {
      meta.cached_tokens = stats.cached;
      meta.hit_ratio = Math.min(1, Math.max(0, stats.cached / stats.prompt));
    }
    if (stats.reasoning_reported) {
      meta.reasoning_ms = stats.reasoning_ms;
    }
    return meta;
  }, []);
  /**
   * PDF mention conversion in flight: `sendMessage` resolves mentions before the
   * turn starts, and a long document would otherwise be a silent pause. Drives
   * the strip above the input row; `null` whenever nothing is converting.
   */
  const [mentionProgress, setMentionProgress] = useState<MentionProgress | null>(null);
  const [maxTokens, setMaxTokens] = useState<number | null>(null);
  const [availableModels, setAvailableModels] = useState<string[]>(["gpt-4o-mini"]);
  const [selectedModel, setSelectedModel] = useState("gpt-4o-mini");
  /** Capabilities per model, learned from the merged capability catalogue. */
  const [modelMetadata, setModelMetadata] = useState<Record<string, ModelMetadata>>({});
  /**
   * Capabilities of the model currently selected in the toolbar. Declared here
   * (not next to its other uses further down) because `sendMessage` and the
   * `@file` popup both need it in their dependency lists.
   */
  const selectedMetadata = modelMetadata[selectedModel];
  /** Thinking depth per model (`reasoning_effort`); absent = provider default. */
  const [reasoningEfforts, setReasoningEfforts] = useState<Record<string, string>>({});
  const [activeToolCount, setActiveToolCount] = useState(0);
  /** Todo panel gate — see `isTodoToolSelected`; config loads after first paint. */
  const [todosToolEnabled, setTodosToolEnabled] = useState(true);
  const [activeMcpCount, setActiveMcpCount] = useState(0);
  const [activeAgentCount, setActiveAgentCount] = useState(0);
  const [useAgentsEnabled, setUseAgentsEnabled] = useState(false);
  /**
   * Plugin toolbar menus: the roster (for each plugin's `menus`) and the
   * master switch (`plugins_enabled`). Refreshed on mount, on focus, when the
   * plugin-state event fires and when the plugin manager closes, so installing
   * a plugin in the manager or toggling the switch in the Tools panel lands
   * without a restart.
   */
  const [pluginViews, setPluginViews] = useState<PluginView[]>([]);
  const [pluginsEnabled, setPluginsEnabled] = useState(false);
  /** Plugin whose own settings page (`config_page`) the modal is showing. */
  const [pluginPageId, setPluginPageId] = useState<string | null>(null);
  /**
   * The plugin manager modal: `null` when closed, `{ pluginId }` when open —
   * a plugin toolbar menu's `plugin` action names the plugin to preselect, the
   * Tools panel's button passes `null`.
   */
  const [pluginManager, setPluginManager] = useState<{ pluginId: string | null } | null>(null);
  /** Bumped when the manager closes, so the toolbar plugin menus re-read the roster. */
  const [pluginRosterVersion, setPluginRosterVersion] = useState(0);
  /**
   * Automatic planning pass, read from the same orchestration config. Kept as
   * its own flag so a turn can run with sub-agents available but planning off.
   */
  const [autoPlanEnabled, setAutoPlanEnabled] = useState(true);
  const [agentStatuses, setAgentStatuses] = useState<Record<string, AgentStatus>>({});
  /**
   * `agent_name → emoji` from the sub-agent roster, kept for the transcript
   * cards' avatars (see `AgentCallCard`). Refreshed whenever the roster is
   * re-read, so renaming or editing an agent's emoji reaches the next card.
   */
  const [agentEmojis, setAgentEmojis] = useState<Record<string, string>>({});
  /**
   * The sub-agent task a transcript card asked to open in the agents panel.
   * `seq` bumps per click so clicking the same card twice focuses again.
   */
  const [agentFocus, setAgentFocus] = useState<{ taskId: string; seq: number } | null>(null);
  /**
   * The meeting room a transcript card asked to open (PATCH v2.24): the
   * mission bus of that card and the task it belongs to. `seq` bumps per click
   * so the same card re-focuses the room.
   */
  const [agentRoom, setAgentRoom] = useState<{
    taskId: string;
    busId: string;
    seq: number;
  } | null>(null);
  /**
   * Live conversation of each sub-agent task, keyed by task id and rendered in
   * the agents side panel. Captured here because the stream events land here;
   * `session_id` keeps another chat's runs out of the panel.
   */
  const [agentTranscripts, setAgentTranscripts] = useState<
    Record<string, AgentTranscriptTask>
  >({});
  /** Transcript chunks waiting for the shared 400 ms flush timer. */
  const pendingTranscriptRef = useRef(
    new Map<string, { text: string; reasoning: string }>()
  );
  /**
   * What the agents panel reads: only the runs of the conversation on screen.
   * A finished run stays in state for its own chat, but it must not stand in
   * the panel after switching to another one (its badge, brief and answer
   * would look like the current chat's). Tasks without a session id belong to
   * the foreground and are kept.
   */
  const panelAgentTranscripts = useMemo(() => {
    const scoped: Record<string, AgentTranscriptTask> = {};
    for (const [taskId, task] of Object.entries(agentTranscripts)) {
      if (task.session_id && task.session_id !== sessionId) continue;
      scoped[taskId] = task;
    }
    return scoped;
  }, [agentTranscripts, sessionId]);
  /**
   * The two ways a running turn blocks on the user, each carrying the
   * conversation it belongs to: a risky command's approval and the
   * `todos ask` question form.
   *
   * Both are app-level *maps* keyed by conversation, and both are routed
   * rather than hosted: the gate (`gateKind` below) renders only the entry of
   * the visible conversation, so a background session's ask can never appear
   * over the chat being read — it shows as a History badge plus one
   * notification and appears the moment the user switches to it.
   *
   * One entry per conversation, because the backend gates per conversation
   * too (`ConfirmState::dialog` / `ask`): a single record here would let one
   * chat's card erase another's, and the erased one is a turn nobody can see
   * any more. Two chats may legitimately wait on the user at the same time;
   * the same chat may not (its second ask queues in the backend).
   */
  const [pendingConfirms, setPendingConfirms] = useState<Record<string, ConfirmRequest>>({});
  const [pendingAsks, setPendingAsks] = useState<Record<string, TodoAskRequest>>({});
  /** The gates of the conversation on screen — everything the UI renders. */
  const pendingConfirm = pendingConfirms[sessionId] ?? null;
  const pendingAsk = pendingAsks[sessionId] ?? null;
  const [backupExporting, setBackupExporting] = useState(false);
  const [backupExportPhase, setBackupExportPhase] = useState<"idle" | "preparing" | "status">("idle");
  const [backupExportStatus, setBackupExportStatus] = useState("");
  const [pendingRetryMessageId, setPendingRetryMessageId] = useState<string | null>(null);
  const [markdownEditorOpen, setMarkdownEditorOpen] = useState(false);
  const [markdownPath, setMarkdownPath] = useState("");
  /** The snapshot the editor was opened with (read once, on mount). */
  const [markdownDraft, setMarkdownDraft] = useState("");
  /** Bumped on every `markdown-edit-open` so the editor remounts on a new file. */
  const [markdownEditorKey, setMarkdownEditorKey] = useState(0);
  /** Whether the opened document has any text — the Export-PDF gate. */
  const [markdownHasContent, setMarkdownHasContent] = useState(false);
  const [markdownSaving, setMarkdownSaving] = useState(false);
  /** The PDF engine runs outside the app; a second click must not start another. */
  const [markdownPdfBusy, setMarkdownPdfBusy] = useState(false);
  /** The editor is the document source: what is printed is what it shows. */
  const markdownEditorRef = useRef<RichMarkdownEditorHandle>(null);
  /** Pending delay timers created by the `timer_set` tool (soonest first). */
  const [timers, setTimers] = useState<TimerEntry[]>([]);
  /** Cross-platform "system awake" lock, shown as a badge above the input. */
  const [sleepLock, setSleepLock] = useState<SleepLockState>({ active: false, holders: 0 });
  /**
   * Wall-clock start of the running turn, so the sleep-lock badge can also
   * show how long this turn has been going. `null` while the chat is idle.
   */
  const [turnStartedAt, setTurnStartedAt] = useState<number | null>(null);
  /** 1 s heartbeat that drives the countdowns in the timer bar. */
  const [timerTick, setTimerTick] = useState(() => Date.now());
  /** Timer that fired for a session the user is not currently in. */
  const [timerNotice, setTimerNotice] = useState<TimerEntry | null>(null);
  /** Background tool tasks of the active turn (`run_in_background`). */
  const [backgroundTasks, setBackgroundTasks] = useState<BackgroundTaskState[]>([]);
  /** >0 while the backend is holding the turn open for background results. */
  const [backgroundWaiting, setBackgroundWaiting] = useState(0);
  /**
   * The human-tone layer, mirrored from the config: `enabled` is the master
   * switch and `proactive` lets it open a quiet chat on its own. Kept in state
   * (not only in a ref) because the resume strip renders or disappears with it.
   */
  const [voiceLayer, setVoiceLayer] = useState<{ enabled: boolean; proactive: boolean }>({
    enabled: true,
    proactive: true,
  });
  /** Unfinished plan of the visible conversation (null = no active list). */
  const [activeTodo, setActiveTodo] = useState<TodoListSummary | null>(null);
  /** When the visible conversation last changed, per the backend. */
  const [lastActivityMs, setLastActivityMs] = useState<number | null>(null);
  /** `sessionId:list.updated_at` the user already pushed aside. */
  const [resumeDismissed, setResumeDismissed] = useState<string | null>(null);
  /** Pacing counters of the proactive layer, loaded once from localStorage. */
  const [initiativeState, setInitiativeState] = useState<InitiativeState>(() =>
    loadInitiativeState(),
  );
  /** Authoritative copy of `initiativeState` for callbacks registered once
   *  (`sendMessage` must clear the streak without depending on the state). */
  const initiativeStateRef = useRef<InitiativeState>(initiativeState);
  /** Transcript scroll container; its position decides whether the view
   *  follows incoming content or stays where the user left it. */
  const messagesRef = useRef<HTMLDivElement>(null);
  /** `true` while the transcript follows new content at the bottom; cleared
   *  when the user scrolls up, re-armed when they come back down. */
  const followBottomRef = useRef(true);
  /** `scrollTop` last applied by the tail-follow effect above. The scrollbar
   *  logic needs to tell that automatic pin-to-bottom apart from a scroll the
   *  user actually made (wheel / thumb drag), otherwise the bar would stay
   *  visible for the whole duration of a streaming reply. */
  const programmaticScrollRef = useRef<number | null>(null);
  /** `hasEarlier`, mirrored for the imperative edge-shade sync: "older turns are
   *  still above this window" is a render fact the scroll handler cannot read
   *  out of the DOM. */
  const hiddenAboveRef = useRef(false);
  /**
   * The row that was under the top edge when the page was prepended, and where
   * it stood; spent by the layout effect that follows it (see
   * `revealEarlierPage`). Read at prepend time, not at request time: the read
   * is asynchronous and the reader keeps scrolling while it runs.
   */
  const pageAnchorRef = useRef<{
    anchor: HTMLElement | null;
    /** Viewport-space top of `anchor` at capture time. */
    top: number;
    /** Layout-space top of `anchor` at capture time (`offsetTop`). */
    offset: number;
    /** `scrollHeight` fallback for the no-anchor case. */
    scrollHeight: number;
    following: boolean;
  } | null>(null);
  /** Frame handle of the prepend anchor follow (`startPrependFollow`); 0 = none. */
  const prependFollowFrameRef = useRef(0);
  /** `scrollHeight` right after the previous viewport fill; `null` when no fill
   *  is in flight. See the fill effect below. */
  const fillMarkRef = useRef<number | null>(null);
  /** A page of older rows is in flight — a continuous scroll asks once. */
  const earlierRequestRef = useRef(false);
  /** `messages.length`, mirrored for the `history-changed` reader, which must
   *  not re-subscribe every time a token lands. */
  const windowCountRef = useRef(0);
  /** The two bars the transcript can scroll under. Their edge shade is
   *  toggled imperatively — it tracks scroll position, not render state, so a
   *  class flip beats re-rendering the whole tree on every scroll event. */
  const toolbarRef = useRef<HTMLElement>(null);
  const inputAreaRef = useRef<HTMLDivElement>(null);
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const inputRowRef = useRef<HTMLDivElement>(null);
  const composerControlsRef = useRef<HTMLDivElement>(null);
  /** Offscreen twin of the textarea, used only to measure wrapped line count
   *  at a fixed width without disturbing the live field (which keeps its CSS
   *  height transition intact). */
  const measureRef = useRef<HTMLTextAreaElement>(null);
  /** The empty-state face. Only written imperatively (two CSS custom
   *  properties) by the pointer-follow effect, never re-rendered. */
  const hopFaceRef = useRef<HTMLDivElement>(null);
  /**
   * The draft as it exists *now*, keyed by session: a paste or a drop resolves
   * its insertion point from an event callback, which may run before React has
   * committed the last keystroke — reading `input` there would splice into a
   * stale string. Per-session: switching conversations restores that
   * conversation's draft instead of carrying the text across.
   */
  const composerDraftRef = useRef(new Map<string, string>());
  composerDraftRef.current.set(sessionId, input);
  /**
   * What each conversation is (or was last) driven with — model and thinking
   * depth. Switching away and back must restore it: the turn keeps running
   * with its own model in the background, and a turn that ended there still
   * belongs to a conversation that was using it. In-memory only, like the
   * toolbar's model choice itself (see `turnSettings.ts`).
   */
  const sessionSettingsRef = useRef(new Map<string, TurnSettings>());
  /** True while a file is dragged over the window (native drag-drop). */
  const [dropActive, setDropActive] = useState(false);
  const cleanupRef = useRef<(() => void) | null>(null);
  /**
   * Closes the visible turn locally when the backend no longer owns it. Its
   * whole settle path is the one terminal event the listener receives; if that
   * event never comes, `streaming` stays set forever (no request, a Stop that
   * cancels nothing), so the reconcile sweep needs a way to close it itself
   * (see `armForegroundAbandon`).
   */
  const abandonTurnRef = useRef<((err: string) => void) | null>(null);
  const themeRef = useRef<ThemeMode>("auto");
  const paletteRef = useRef<Palette>("default");
  /** Blob URL of the configured chat background (Settings thumbnail + preview). */
  const [chatBackgroundUrl, setChatBackgroundUrl] = useState<string | null>(null);
  /** The config names a photo, but its file could not be read back. */
  const [chatBackgroundMissing, setChatBackgroundMissing] = useState(false);
  /** Settings → Run: notify when minimized / unfocused. Read into
   * an argument by `notifyTurnSettled` call sites, never captured live. */
  const notifyWhenHiddenRef = useRef(true);
  const currentAssistantMessageIdRef = useRef<string | null>(null);
  const hasRunningToolCallRef = useRef(false);
  /**
   * The latest `saveHistory` write of the current turn. A failed attempt
   * persists its partial reply asynchronously; retrying truncates the session
   * before the next request, so it must wait for that insert to land first —
   * otherwise the deleted row could be written right after the DELETE.
   */
  const pendingTurnWriteRef = useRef<Promise<unknown> | null>(null);
  /**
   * Latest transcript, readable from click handlers without listing `messages`
   * in their dependency arrays. Every streamed token swaps the array, so a
   * callback that depended on it would change identity once per delta and
   * defeat `React.memo` on the transcript rows — the whole history would
   * re-render per token. Synced in a layout effect (before paint) so a handler
   * can never read a transcript older than the committed render.
   */
  const messagesDataRef = useRef<Message[]>(messages);
  useLayoutEffect(() => {
    messagesDataRef.current = messages;
  }, [messages]);
  /** True while a retry is cleaning up before its request starts. */
  const retryingRef = useRef(false);
  const currentToolCallsRef = useRef<ToolCallEntry[]>([]);
  /**
   * Characters of body text the live foreground turn has accumulated.
   *
   * A tool row opened now is stamped with this anchor (its `text_at`), which
   * is what lets the transcript put the row back between the prose that
   * preceded its round and the prose that follows (`utils/turnFlow.ts`). Reset
   * when a turn starts; rewound with `onRetry`.
   */
  const streamAnchorRef = useRef(0);
  /** Mission bus of the current turn; old bus events must not touch new rows. */
  const currentMbusIdRef = useRef<string | null>(null);
  /**
   * Buffered sub-agent stream state per task, flushed on a timer:
   * `text` is `agent-task-token` content, `reasoning` counts thinking chars.
   */
  const pendingAgentTokensRef = useRef<
    Map<string, { text: string; reasoning: number }>
  >(new Map());
  /** Resume prompts from fired timers, plus mid-turn injections that arrived
   *  after the turn's last request. Sent one at a time once the chat is idle,
   *  so the turn order stays intact. Each prompt carries the session it was
   *  made in: the auto-send only fires inside that chat, so a prompt queued
   *  before a session switch can never be posted into another conversation. */
  const [pendingAutoPrompts, setPendingAutoPrompts] = useState<PendingAutoPrompt[]>([]);
  // ── Plan mode (per-conversation, read-only planning) ─────────────────────
  /** The visible conversation's switch (`session_meta.plan_mode`). */
  const [planMode, setPlanMode] = useState(false);
  /** The plan file summary behind the strip above the composer. */
  const [planView, setPlanView] = useState<PlanView | null>(null);
  /** The plan review overlay: the snapshot it opened with (`null` = closed). */
  const [planReview, setPlanReview] = useState<PlanView | null>(null);
  // ── Research mode (per-conversation deep research + report file) ────────
  /** The visible conversation's switch (`session_meta.research_mode`). */
  const [researchMode, setResearchMode] = useState(false);
  /** The report file behind the `打开调研报告` button and the report overlay. */
  const [researchView, setResearchView] = useState<ResearchView | null>(null);
  /** Whether the research report overlay is open. The view stays live: a
   *  `research-updated` revision refreshes it while the overlay is open. */
  const [researchOpen, setResearchOpen] = useState(false);
  /** Injections accepted by the running turn that have not reached a request
   *  yet, shown as queued chips above the input. */
  const [pendingInjections, setPendingInjections] = useState<ChatInjection[]>([]);
  /** Authoritative copy of `pendingInjections` for the once-registered event
   *  listener and the turn-end callback, neither of which may read stale state. */
  const pendingInjectionsRef = useRef<ChatInjection[]>([]);
  /** Injections already delivered to a request during the turn that is
   *  streaming now — persisted with the assistant row in `onDone`. */
  const currentInjectionsRef = useRef<ChatInjection[]>([]);
  /** Latest active session for the timer listener (registered once). */
  const sessionIdRef = useRef(sessionId);
  // ── Multi-session (background turns) ─────────────────────────────────────
  /**
   * Turn id the streaming request minted (`chatCompletion` publishes it) and
   * the user row it answers. A handoff to a background driver needs both:
   * events filter on the id, the seed carries the row.
   */
  const currentTurnIdRef = useRef<string | null>(null);
  const currentUserMsgIdRef = useRef<string | null>(null);
  /**
   * Background turn drivers, keyed by session id. Each owns exactly one
   * running turn of one conversation: it keeps listening after the user
   * switched away and persists the row when the turn settles. A session is
   * owned by the foreground OR a driver, never both.
   */
  const driversRef = useRef(new Map<string, BackgroundTurnDriver>());
  /** Render copy of the driver map; bumped whenever ownership changes. */
  const [driversVersion, setDriversVersion] = useState(0);
  const bumpDrivers = useCallback(() => setDriversVersion((v) => v + 1), []);
  /**
   * Sessions whose turn is running somewhere in this window, keyed by session
   * id (from the backend `turn-state` event family). The History panel's
   * running badges read this; composer gating reads it for the visible one.
   */
  const [runningSessions, setRunningSessions] = useState<
    Record<string, RunningSession>
  >({});
  /**
   * What each conversation is doing to the shared workspace, keyed by session
   * id — the History panel's file badges. Polled rather than pushed: a write
   * guard lasts milliseconds (there is no event to subscribe to) and
   * `turn-state` says nothing about files, so a borrowed snapshot is the only
   * truthful source. Empty means "nothing observed", never "nothing running".
   */
  const [sessionActivity, setSessionActivity] = useState<Record<string, SessionActivityView>>({});
  /**
   * `streaming` as a ref, for the driver bookkeeping callbacks: they must not
   * re-create themselves (and re-subscribe every listener) each time a turn
   * starts or ends.
   */
  const streamingRef = useRef(false);
  useEffect(() => {
    streamingRef.current = streaming;
  }, [streaming]);

  /**
   * Adopt the backend's convertible-mention registry: the built-in converters
   * plus whatever an enabled parser plugin declared (`convertible_extensions`).
   *
   * Re-read at startup, when the window regains focus and when the plugin
   * manager modal closes (`closePluginManager`): installing a `.epub` parser
   * there is invisible here until one of those happens, and a format the
   * backend can read must show up in the `@` popup without restarting the app.
   */
  useEffect(() => {
    void refreshConvertibleExtensions();
    let lastRefresh = Date.now();
    const onFocus = (): void => {
      // Focus fires on every click back into the window, and the registry only
      // changes when a plugin is installed or toggled: a few seconds of
      // staleness is free, an invoke per click is noise.
      if (Date.now() - lastRefresh < 3000) return;
      lastRefresh = Date.now();
      void refreshConvertibleExtensions();
    };
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, []);
  /** Serialises reconcile sweeps (focus + mount + switch can overlap). */
  const reconcilingRef = useRef(false);
  /** Pending grace timer for the foreground abandon check. */
  const abandonTimerRef = useRef<number | null>(null);

  /**
   * Load the workspace skill status and derive the enabled list.
   *
   * The status file is the source of truth and lives next to the workspace's
   * skills, so switching workspaces loads a different selection instead of
   * pruning a global one. Names whose folder has gone missing are kept in the
   * file but filtered out here, so only resolvable skills reach the model.
   */
  const loadSkillStatus = useCallback(async (): Promise<void> => {
    const status = await getSkillsStatus();
    const enabled = Object.entries(status.skills)
      .filter(([, entry]) => entry.enabled)
      .map(([name]) => name);
    let resolvable = enabled;
    try {
      resolvable = await filterExistingSkills(enabled);
    } catch (err) {
      // If validation itself fails (IPC error), keep the selection rather than
      // silently dropping the user's active skills.
      console.error("Failed to validate active skills", err);
    }
    setSkillStatus(status);
    setActiveSkillIds(resolvable);
    setSkillStatusLoaded(true);
  }, []);

  /**
   * Load the configured background photo and paint it.
   *
   * A config path whose file has gone missing (an old backup, a cleaned
   * app-data folder) clears the photo instead of failing the config load.
   */
  const applyChatBackgroundFromConfig = useCallback(async (cfg: AppConfig) => {
    if (!cfg.chat_background) {
      await applyChatBackground(null);
      setChatBackgroundUrl(null);
      setChatBackgroundMissing(false);
      return;
    }
    try {
      const dataUrl = await readChatBackground();
      setChatBackgroundUrl(await applyChatBackground(dataUrl));
      setChatBackgroundMissing(dataUrl === null);
    } catch (err) {
      console.error("Failed to load the chat background", err);
      await applyChatBackground(null);
      setChatBackgroundUrl(null);
      setChatBackgroundMissing(true);
    }
  }, []);

  /** Reload persisted config into the UI, pruning skills that no longer exist. */
  const applyConfigToUi = useCallback(async (): Promise<AppConfig> => {
    const cfg = await getConfig();
    if (!startupReported) {
      performance.mark("boot:config-loaded");
      reportStartupTiming();
    }
    const catalog = Array.from(new Set([...(cfg.model_catalog ?? []), cfg.model].filter(Boolean)));
    setAvailableModels(catalog.length > 0 ? catalog : ["gpt-4o-mini"]);
    setSelectedModel(cfg.model || "gpt-4o-mini");
    setMaxTokens(cfg.model_context_lengths?.[cfg.model] ?? cfg.model_settings?.max_tokens ?? null);
    setModelMetadata(cfg.model_metadata ?? {});
    setReasoningEfforts(cfg.model_reasoning_effort ?? {});
    setActiveToolCount((cfg.selected_tools ?? []).length);
    setTodosToolEnabled(isTodoToolSelected(cfg.selected_tools));
    setSelfEvolutionMode(cfg.self_evolution_mode ?? false);
    setPinModel(cfg.pin_model ?? false);
    // A result bubble belongs to the workspace/config it was produced in; a
    // reload, backup import or workspace switch must not carry it over.
    setDreamResult(null);
    // The config is the source of truth for the UI language (localStorage is
    // only a first-paint cache), so a backup import can switch it too.
    const language = normalizeLocale(cfg.language);
    if (language) setLocale(language);
    // The photo is app-wide, but a backup restore replaces it and a reload has
    // to repaint it; this is the one path both go through.
    void applyChatBackgroundFromConfig(cfg);
    return cfg;
  }, [setLocale, applyChatBackgroundFromConfig]);

  // Silent update probe on startup: it never blocks the chat and never surfaces
  // errors — Settings has an explicit "Check for updates" action instead.
  // Deferred a few seconds: the probe's GitHub round trip can take seconds on
  // a slow route, and the first moments after mount should not share CPU /
  // network with it. The timer is cleared on unmount — which in dev
  // StrictMode also collapses the double-mounted effect into one probe per
  // launch, so the update check no longer logs twice.
  useEffect(() => {
    let cancelled = false;
    const timer = window.setTimeout(() => {
      (async () => {
        try {
          const cfg = await getConfig();
          if (cfg.check_updates_on_startup === false) return;
          const info = await checkUpdate();
          if (!cancelled && info.has_update) setUpdateInfo(info);
        } catch (err) {
          console.error("Update check failed", err);
        }
      })();
    }, STARTUP_UPDATE_PROBE_DELAY_MS);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, []);

  // KaTeX arrives on idle: math renders as escaped source text until the
  // module is in (see `utils/markdownMath.ts`), so the first paint never
  // parses the ~250 KB library. The 1 s delay keeps it clear of the boot's
  // first frames; the silent update probe follows at 5 s.
  useEffect(() => {
    const timer = window.setTimeout(() => {
      preloadKatex().catch((err) => console.warn("[startup] katex preload failed", err));
    }, 1000);
    return () => window.clearTimeout(timer);
  }, []);

  // The voice master switch is a config value, not per-window state: read it
  // once so the titlebar microphone entry is right from the first frame.
  useEffect(() => {
    getConfig()
      .then((cfg) => setVoiceInputEnabled(cfg.voice_input?.enabled !== false))
      .catch(console.error);
  }, []);

  // The sidebar panels are lazy chunks (the `lazy()` calls above); prefetch
  // them once the browser is idle so the first open of each panel paints
  // instantly. A dynamic import resolves through the module cache, so these
  // are exactly the modules the lazy() calls later reuse — nothing loads twice.
  useEffect(() => {
    let cancelled = false;
    const prefetch = () => {
      if (cancelled) return;
      void import("./components/SettingsPanel");
      void import("./components/SkillsPanel");
      void import("./components/ToolsPanel");
      void import("./components/McpPanel");
      void import("./components/AgentsPanel");
      void import("./components/UpdatePanel");
      void import("./components/MarkdownPreview");
      void import("./components/HistoryPanel");
    };
    if (typeof window.requestIdleCallback === "function") {
      const handle = window.requestIdleCallback(prefetch, { timeout: 3000 });
      return () => {
        cancelled = true;
        window.cancelIdleCallback(handle);
      };
    }
    const timer = window.setTimeout(prefetch, 2000);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, []);

  const updateActiveAssistantToolCalls = useCallback((toolCalls: ToolCallEntry[]) => {
    const assistantId = currentAssistantMessageIdRef.current;
    // Every row opens at the turn's current body offset: that anchor is where
    // the transcript's flow slots this round (`utils/turnFlow.ts`). A row that
    // already carries one is never re-stamped — only its status changes.
    const anchor = streamAnchorRef.current;
    const stamped = toolCalls.some((entry) => entry.text_at === undefined)
      ? toolCalls.map((entry) =>
          entry.text_at === undefined ? { ...entry, text_at: anchor } : entry
        )
      : toolCalls;
    if (stamped !== toolCalls) currentToolCallsRef.current = stamped;
    if (!assistantId) return;

    setMessages((prev) =>
      prev.map((message) =>
        message.id === assistantId
          ? { ...message, tool_calls: stamped }
          : message
      )
    );
  }, []);

  /**
   * Mark one visible tool row's state, leaving everything else on it alone.
   *
   * Used by the approval gate: a call that is waiting for the user is neither
   * running nor stuck, and the row has to say so on its own.
   */
  const markToolCallStatus = useCallback(
    (callId: string, status: ToolCallStatus, onlyFrom?: ToolCallStatus) => {
      const target = currentToolCallsRef.current.find((tc) => tc.task_id === callId);
      if (!target || (onlyFrom && target.status !== onlyFrom)) return;
      currentToolCallsRef.current = currentToolCallsRef.current.map((tc) =>
        tc.task_id === callId ? { ...tc, status } : tc
      );
      updateActiveAssistantToolCalls(currentToolCallsRef.current);
    },
    [updateActiveAssistantToolCalls]
  );

  /**
   * `request_id → call_id` of the approvals this window is waiting on.
   *
   * `confirm-closed` only carries the request: the row that has to stop saying
   * "waiting for approval" is found through this map.
   */
  const confirmCallIdsRef = useRef(new Map<string, string>());

  /**
   * Buffer streamed sub-agent text / reasoning for the panel transcript.
   *
   * Same 400 ms flush as the task rows: a fast run repaints the side panel at
   * most ~2.5 times per second, and the tail cap keeps a runaway stream from
   * holding megabytes in memory.
   */
  const bufferAgentTranscript = useCallback(
    (taskId: string, delta: { text?: string; reasoning?: string }) => {
      if (!delta.text && !delta.reasoning) return;
      const buffered = pendingTranscriptRef.current.get(taskId) ?? {
        text: "",
        reasoning: "",
      };
      pendingTranscriptRef.current.set(taskId, {
        text: delta.text
          ? (buffered.text + delta.text).slice(-TRANSCRIPT_MAX_CHARS)
          : buffered.text,
        reasoning: delta.reasoning
          ? (buffered.reasoning + delta.reasoning).slice(-TRANSCRIPT_MAX_CHARS)
          : buffered.reasoning,
      });
    },
    []
  );

  /** Apply the buffered chunks to `agentTranscripts` on the 400 ms tick. */
  const flushAgentTranscripts = useCallback(() => {
    const pending = pendingTranscriptRef.current;
    if (pending.size === 0) return;
    const chunks = new Map(pending);
    pending.clear();
    setAgentTranscripts((prev) => {
      let next = prev;
      for (const [taskId, chunk] of chunks) {
        const task = next[taskId];
        if (!task) continue;
        let entries = task.entries;
        if (chunk.reasoning) {
          entries = pushTranscriptEntry(entries, "reasoning", chunk.reasoning);
        }
        if (chunk.text) entries = pushTranscriptEntry(entries, "text", chunk.text);
        next = {
          ...next,
          [taskId]: { ...task, entries: trimTranscript(entries), updated_at: Date.now() },
        };
      }
      return next;
    });
  }, []);

  /** Start (or restart) the transcript of a task that just began running. */
  const registerAgentTranscript = useCallback(
    (task: {
      task_id: string;
      agent_id: string;
      agent_name: string;
      prompt?: string;
      session_id?: string | null;
    }) => {
      setAgentTranscripts((prev) => {
        const next: Record<string, AgentTranscriptTask> = {
          ...prev,
          [task.task_id]: {
            task_id: task.task_id,
            agent_id: task.agent_id,
            agent_name: task.agent_name,
            status: "running",
            prompt: task.prompt,
            session_id: task.session_id ?? null,
            entries: [],
            updated_at: Date.now(),
          },
        };
        // Keep the newest runs only: the panel cannot show more, and the rest
        // would linger in state for the rest of the session.
        const keep = Object.values(next)
          .sort((a, b) => b.updated_at - a.updated_at)
          .slice(0, TRANSCRIPT_MAX_TASKS)
          .map((item) => item.task_id);
        const bounded: Record<string, AgentTranscriptTask> = {};
        for (const id of keep) bounded[id] = next[id];
        return bounded;
      });
    },
    []
  );

  /** Mark a task's transcript settled; the conversation stays readable. */
  const settleAgentTranscript = useCallback(
    (taskId: string, status: AgentTranscriptTask["status"]) => {
      pendingTranscriptRef.current.delete(taskId);
      setAgentTranscripts((prev) => {
        const task = prev[taskId];
        if (!task) return prev;
        return { ...prev, [taskId]: { ...task, status, updated_at: Date.now() } };
      });
    },
    []
  );

  /** A tool call inside a task is a discrete line, applied immediately. */
  const appendAgentTranscriptTool = useCallback((taskId: string, label: string) => {
    if (!taskId || !label) return;
    setAgentTranscripts((prev) => {
      const task = prev[taskId];
      if (!task) return prev;
      const entries = trimTranscript(pushTranscriptEntry(task.entries, "tool", label));
      return { ...prev, [taskId]: { ...task, entries, updated_at: Date.now() } };
    });
  }, []);

  /**
   * Apply the buffered sub-agent stream to the task rows.
   *
   * The 400 ms timer keeps a fast stream from re-rendering the transcript per
   * token, while the first chunk of a task is applied immediately (the caller
   * flushes on the leading edge) so a row never sits blank after it starts.
   * A task row keeps its planner description and its own status: content goes
   * to `summary`, reasoning to the `thinking` counter, tool calls to
   * `activity`.
   */
  const flushAgentTokenBuffers = useCallback(() => {
    // The panel transcript rides the same tick, so a stream repaints the list
    // at most ~2.5 times per second instead of once per token.
    flushAgentTranscripts();
    const pending = pendingAgentTokensRef.current;
    if (pending.size === 0) return;
    const chunks = new Map(pending);
    pending.clear();

    currentToolCallsRef.current = currentToolCallsRef.current.map((entry) => {
      const chunk = chunks.get(entry.task_id);
      if (!chunk) return entry;

      if (entry.kind === "agent") {
        const reasoning = (entry.thinking?.chars ?? 0) + chunk.reasoning;
        return {
          ...entry,
          summary: chunk.text
            ? ((entry.summary ?? "") + chunk.text).slice(-1200)
            : entry.summary,
          // A new reasoning burst follows the previous tool: drop its activity
          // line so the live thinking counter is what the row shows. Streamed
          // content ends the thinking phase, so the answer becomes visible.
          activity: chunk.reasoning > 0 ? undefined : entry.activity,
          thinking: chunk.text
            ? undefined
            : reasoning > 0
              ? {
                  chars: reasoning,
                  started_at: entry.thinking?.started_at ?? Date.now(),
                }
              : entry.thinking,
        };
      }

      const output = ((entry.summary ?? "") + chunk.text).slice(-1200);
      const lastLine = chunk.text
        .split("\n")
        .map((line) => line.trim())
        .filter((line) => line.length > 0)
        .pop();
      return {
        ...entry,
        summary: output,
        description: lastLine ? lastLine.slice(0, 140) : entry.description,
      };
    });
    updateActiveAssistantToolCalls(currentToolCallsRef.current);
  }, [flushAgentTranscripts, updateActiveAssistantToolCalls]);

  /**
   * Adds a stream delta to a task's buffer and applies it immediately when the
   * row has nothing visible yet (the first content / reasoning chunk of that
   * task). Later chunks stay batched in the 400 ms flush.
   */
  const appendAgentBuffer = useCallback(
    (taskId: string, delta: { text?: string; reasoning?: number }) => {
      const buffered = pendingAgentTokensRef.current.get(taskId) ?? {
        text: "",
        reasoning: 0,
      };
      pendingAgentTokensRef.current.set(taskId, {
        text: delta.text
          ? (buffered.text + delta.text).slice(-4000)
          : buffered.text,
        reasoning: buffered.reasoning + (delta.reasoning ?? 0),
      });
      const entry = currentToolCallsRef.current.find(
        (item) => item.task_id === taskId
      );
      if (entry && !entry.summary && !entry.thinking) flushAgentTokenBuffers();
    },
    [flushAgentTokenBuffers]
  );

  /**
   * Paint the scroll-edge shade on a boundary only while the transcript hides
   * content past it — top shade when the first message has scrolled out above,
   * bottom shade when more messages remain below. At the very top / bottom the
   * corresponding shade is gone, so the edges "rest" against the bars.
   */
  /** Last shade written per bar, so a no-op scroll does not touch the class. */
  const scrollEdgesRef = useRef<{
    toolbar: HTMLElement | null;
    inputArea: HTMLElement | null;
    toolbarShaded: boolean;
    inputAreaShaded: boolean;
  }>({ toolbar: null, inputArea: null, toolbarShaded: false, inputAreaShaded: false });
  /** The pending scroll frame of `handleMessagesScroll` (0 = none). */
  const scrollFrameRef = useRef(0);
  const syncScrollEdges = useCallback(() => {
    const el = messagesRef.current;
    if (!el) return;
    const scrollable = el.scrollHeight - el.clientHeight > 1;
    // The top shade stays on while older turns are still unmounted above the
    // window: at `scrollTop` 0 there is content left for the reader to reach.
    const atTop = el.scrollTop <= 0 && !hiddenAboveRef.current;
    const atBottom = el.scrollTop + el.clientHeight >= el.scrollHeight - 1;
    const top = scrollable && !atTop;
    const bottom = scrollable && !atBottom;
    const previous = scrollEdgesRef.current;
    // The two bars carry the glass treatment, so a class write is a style
    // invalidation; only touch a bar when its shade really flips (or when the
    // element itself was swapped).
    const toolbar = toolbarRef.current;
    if (toolbar !== previous.toolbar || top !== previous.toolbarShaded) {
      previous.toolbar = toolbar;
      previous.toolbarShaded = top;
      toolbar?.classList.toggle("is-scrolled", top);
    }
    const inputArea = inputAreaRef.current;
    if (inputArea !== previous.inputArea || bottom !== previous.inputAreaShaded) {
      previous.inputArea = inputArea;
      previous.inputAreaShaded = bottom;
      inputArea?.classList.toggle("is-scrolled", bottom);
    }
  }, []);

  /**
   * Follow the tail only while the transcript is already at the bottom.
   * Streaming updates `messages` many times per second; a view the user
   * scrolled up to re-read must not be yanked back down by incoming tokens.
   *
   * `scrollTop` (not `scrollIntoView({ behavior: "smooth" })`) pins the view
   * instantly — a smooth animation lags behind a fast stream, and that lag
   * would look like "scrolled away from the bottom" to the scroll handler.
   */
  useEffect(() => {
    const el = messagesRef.current;
    if (!el) return;
    if (followBottomRef.current) {
      el.scrollTop = el.scrollHeight;
      // Read back immediately: the browser clamps to the real maximum.
      programmaticScrollRef.current = el.scrollTop;
    }
    syncScrollEdges();
  }, [messages, syncScrollEdges]);

  /**
   * Mount one page of older turns, keeping the reader's place.
   *
   * The rows are *not* in memory any more: the window holds what the reader has
   * visited, so this reads the page above its oldest row from the database. The
   * read is local (SQLite, one indexed range) and small — the felt cost is
   * mounting it, which is why a page is a few turns and a transition (see
   * below), and why it starts a screenful before the top edge instead of on it.
   *
   * A page lands *above* the window and its height would push everything down:
   * the scroller is read immediately before the prepend and the layout effect
   * below spends it.
   */
  const revealEarlierPage = useCallback(() => {
    if (!hasEarlier || earlierRequestRef.current) return;
    const el = messagesRef.current;
    const session = sessionIdRef.current;
    const oldest = messages[0]?.dbId;
    if (!el || !session || oldest === undefined) return;
    earlierRequestRef.current = true;
    void loadSessionMessagePage(session, oldest, TRANSCRIPT_PAGE_ROWS)
      .then((page) => {
        // The read is asynchronous: the reader may have switched conversations
        // while it ran, and these rows would land in a transcript they do not
        // belong to.
        if (sessionIdRef.current !== session) return;
        const rows = recordsToMessages(page.messages);
        if (rows.length > 0) {
          // Anchor on the row that is under the top edge: it is the content the
          // reader is looking at, and it keeps its identity across the prepend
          // (React keys by message id). The layout effect puts it back.
          const edge = el.getBoundingClientRect().top;
          const anchor = [...el.children].find(
            (child) => child.getBoundingClientRect().bottom > edge + 1,
          );
          pageAnchorRef.current = {
            anchor: anchor instanceof HTMLElement ? anchor : null,
            top: anchor ? anchor.getBoundingClientRect().top : 0,
            offset: anchor instanceof HTMLElement ? anchor.offsetTop : 0,
            scrollHeight: el.scrollHeight,
            following: followBottomRef.current,
          };
          // A transition: rendering a page of replies is ~50–90 ms of markdown
          // and DOM work, and the reader is scrolling right now — React may
          // slice that work and keep the wheel answering between slices.
          startTransition(() => {
            setMessages((current) => [...rows, ...current]);
          });
        }
        setHasEarlier(page.has_more);
      })
      .catch((err) => console.error("Failed to load earlier messages", err))
      .finally(() => {
        earlierRequestRef.current = false;
      });
  }, [hasEarlier, messages]);

  /** Cancel a running prepend follow (a new prepend, unmount). */
  const stopPrependFollow = useCallback(() => {
    if (prependFollowFrameRef.current) {
      cancelAnimationFrame(prependFollowFrameRef.current);
      prependFollowFrameRef.current = 0;
    }
  }, []);

  /**
   * Keep the anchored row where the layout effect put it while the prepended
   * page's slots hydrate on the frames that follow (`utils/replyWindow.ts`).
   *
   * The row's viewport position is `contentTop + offsetInContent - scrollTop`.
   * A frame's change splits into the reader's own scrolling (a `scrollTop`
   * change) and a layout change above the row (a hydrated block is taller or
   * shorter than its estimate was): that layout part is exactly
   * `(top - previousTop) + (scrollTop - previousScrollTop)`, and adding it to
   * `scrollTop` leaves the row where the reader had it — scrolling included.
   *
   * Bounded: it ends once layout has been still for a few frames and nothing
   * is queued to hydrate, and in any case after `PREPEND_FOLLOW_MAX_FRAMES`.
   */
  const startPrependFollow = useCallback(
    (el: HTMLElement, anchor: HTMLElement) => {
      stopPrependFollow();
      let top = anchor.getBoundingClientRect().top;
      let scrollTop = el.scrollTop;
      let frames = 0;
      let quiet = 0;
      const step = () => {
        prependFollowFrameRef.current = 0;
        frames += 1;
        if (!anchor.isConnected || frames > PREPEND_FOLLOW_MAX_FRAMES) return;
        const nextTop = anchor.getBoundingClientRect().top;
        const nextScrollTop = el.scrollTop;
        const layoutDelta = nextTop - top + (nextScrollTop - scrollTop);
        if (Math.abs(layoutDelta) > 0.5) {
          el.scrollTop = nextScrollTop + layoutDelta;
          // Our own move: the scrollbar logic must not read it as the reader
          // scrolling (`programmaticScrollRef`).
          programmaticScrollRef.current = el.scrollTop;
          quiet = 0;
        } else {
          quiet += 1;
        }
        top = anchor.getBoundingClientRect().top;
        scrollTop = el.scrollTop;
        if (quiet >= PREPEND_FOLLOW_QUIET_FRAMES && !hasPendingWindowHydration()) return;
        prependFollowFrameRef.current = requestAnimationFrame(step);
      };
      prependFollowFrameRef.current = requestAnimationFrame(step);
    },
    [stopPrependFollow],
  );

  // The follow is a bare frame loop; it must not outlive the component.
  useEffect(() => stopPrependFollow, [stopPrependFollow]);

  /**
   * Put the reader back where the page found them, before the browser paints.
   *
   * A layout effect rather than a `requestAnimationFrame`: a scroll event
   * schedules its render at continuous-event priority, so a frame callback can
   * run *before* the new rows are in the DOM. The delta then reads 0 and the
   * view jumps by the height of the whole page — measured on the 400-row probe:
   * the previous scroll offset (92,786 px) lost in one reach of the top edge.
   *
   * The correction is measured on the anchored row, not on `scrollHeight`. A
   * `scrollHeight` delta is added *on top of* whatever the browser's own scroll
   * anchoring already did — Chromium moves `scrollTop` itself when content is
   * inserted above the viewport, and the probe caught exactly that: a 10,990 px
   * page corrected twice (614 → 22,595 instead of 11,604). The row's viewport
   * position already reflects both, so it needs no such accounting; the clamp
   * keeps a reader who kept scrolling during the read from being pulled back.
   */
  useLayoutEffect(() => {
    const pending = pageAnchorRef.current;
    const el = messagesRef.current;
    if (!pending || !el) return;
    pageAnchorRef.current = null;
    if (pending.following) {
      el.scrollTop = el.scrollHeight;
    } else if (pending.anchor && pending.anchor.isConnected) {
      const inserted = pending.anchor.offsetTop - pending.offset;
      const moved = pending.anchor.getBoundingClientRect().top - pending.top;
      const correction = Math.min(Math.max(moved, 0), Math.max(inserted, 0));
      if (correction > 0.5) el.scrollTop += correction;
    } else {
      const delta = el.scrollHeight - pending.scrollHeight;
      if (delta > 0) el.scrollTop += delta;
    }
    // A programmatic move, not a wheel: the scrollbar must not stay revealed
    // for it (see `programmaticScrollRef`).
    programmaticScrollRef.current = el.scrollTop;
    syncScrollEdges();
    // The correction above accounts for the prepended page as it landed. Its
    // windowed slots hydrate on the frames that follow (`utils/replyWindow.ts`)
    // and every hydrated block above the reader moves it again: follow the
    // anchored row for a short while, adding each frame's layout delta above
    // it to `scrollTop` — the reader's own scrolling in that frame is kept.
    stopPrependFollow();
    if (!pending.following && pending.anchor && pending.anchor.isConnected) {
      startPrependFollow(el, pending.anchor);
    }
  }, [messages, syncScrollEdges, startPrependFollow, stopPrependFollow]);

  /**
   * Re-arm the follow once the user scrolls back to (near) the bottom, and ask
   * for the next page *before* the top edge is reached.
   *
   * The margin is a screenful (`clientHeight`, with `TRANSCRIPT_EDGE_PX` as the
   * floor for a very short window) rather than a fixed 320 px: the page has to
   * be read and mounted while the reader is still scrolling, or the scroll
   * arrives at the top and stops there waiting for rows that have not been
   * asked for yet.
   */
  const handleMessagesScroll = useCallback((event: React.UIEvent<HTMLDivElement>) => {
    const el = event.currentTarget;
    // A wheel or a scrollbar drag fires this at display rate, and each call
    // read three layout metrics and rewrote the bars' classes. Fold the burst
    // into one measurement per frame. Scroll events and frame callbacks run in
    // the same rendering step (scroll steps first), so `followBottomRef` is
    // still fresh before a token commit from a later task can read it.
    if (scrollFrameRef.current) return;
    scrollFrameRef.current = requestAnimationFrame(() => {
      scrollFrameRef.current = 0;
      followBottomRef.current = el.scrollHeight - el.scrollTop - el.clientHeight <= 48;
      if (hasEarlier && el.scrollTop <= Math.max(TRANSCRIPT_EDGE_PX, el.clientHeight)) {
        revealEarlierPage();
      }
      syncScrollEdges();
    });
  }, [hasEarlier, revealEarlierPage, syncScrollEdges]);

  /**
   * Fill a viewport the mounted rows do not fill.
   *
   * A window shorter than the scroller cannot be scrolled, so its top edge
   * would never ask for the rows above it: a conversation of one-line messages
   * would hide everything older behind an unscrollable stub. Every page lowers
   * the window's oldest id, so filling this way ends at the head — but only once
   * the rows are really in the DOM. While the lazy `ChatMessage` chunk loads,
   * the transcript is an empty box and every height reads 0; without the
   * `childElementCount` and `fillMark` guards the fill raced that empty box all
   * the way to five pages and a 422 ms block on the probe.
   */
  const maybeFillViewport = useCallback(() => {
    const el = messagesRef.current;
    if (!el || !hasEarlier) {
      fillMarkRef.current = null;
      return;
    }
    if (el.scrollHeight - el.clientHeight > 1) {
      fillMarkRef.current = null;
      return;
    }
    if (el.childElementCount === 0) return;
    // The previous fill added no height, so another page would not make the
    // transcript scrollable either.
    const mark = fillMarkRef.current;
    if (mark !== null && el.scrollHeight <= mark) return;
    fillMarkRef.current = el.scrollHeight;
    revealEarlierPage();
  }, [hasEarlier, revealEarlierPage]);

  /** Keep `hiddenAboveRef` in step with the window, re-evaluate the shade, fill. */
  useEffect(() => {
    hiddenAboveRef.current = hasEarlier;
    windowCountRef.current = messages.length;
    syncScrollEdges();
    maybeFillViewport();
  }, [hasEarlier, messages.length, maybeFillViewport, syncScrollEdges]);

  /**
   * The transcript's children change without a render of this component — the
   * lazy `ChatMessage` chunk resolving for the first time is the one that
   * matters. Two things have to survive it:
   *
   * - A view pinned to the bottom. Every switch starts pinned, and while the
   *   chunk was loading the box was empty, so the pin clamped to 0 and the view
   *   stayed on the *oldest* mounted turn once the rows arrived (measured on the
   *   400-row probe: `scrollTop` 0 with 11,012 px of content).
   * - A window still shorter than the scroller, which may only now have a
   *   height to measure (`maybeFillViewport`).
   */
  useEffect(() => {
    const el = messagesRef.current;
    if (!el) return;
    // Coalesce bursts of mutations into one layout write per frame: a page's
    // thinking traces / hydrated reply blocks can mutate the subtree several
    // times in one task, and reading `scrollHeight` on every mutation forces a
    // synchronous layout each time.
    let frame = 0;
    const observer = new MutationObserver(() => {
      if (frame) return;
      frame = requestAnimationFrame(() => {
        frame = 0;
        if (!messagesRef.current) return;
        if (followBottomRef.current) {
          el.scrollTop = el.scrollHeight;
          programmaticScrollRef.current = el.scrollTop;
        }
        syncScrollEdges();
        maybeFillViewport();
      });
    });
    observer.observe(el, { childList: true });
    return () => {
      observer.disconnect();
      if (frame) cancelAnimationFrame(frame);
    };
  }, [maybeFillViewport, syncScrollEdges]);

  /**
   * Show a stored conversation from its newest page.
   *
   * The one entry every "show a stored conversation" path shares: the history
   * panel, the notification card and the webview resume. A running turn never
   * comes through here — its driver owns the transcript and streams it live.
   *
   * `msgs` is the loaded *window*, not the conversation: the rows above it stay
   * in the database and are read as the reader scrolls up
   * (`revealEarlierPage`); the model's context is read from that same table by
   * `chat_completion`, so nothing depends on this array being complete.
   * `hasEarlierRows` is the page's own `has_more` — whether scrolling up has
   * anything to find.
   */
  const showTranscript = useCallback((msgs: Message[], hasEarlierRows: boolean) => {
    setMessages(msgs);
    setHasEarlier(hasEarlierRows);
  }, []);

  // A resize (window, banner, sidebar) changes how much of the transcript fits
  // without scrolling, so the edge shades must be re-evaluated too.
  useEffect(() => {
    const el = messagesRef.current;
    if (!el) return;
    const observer = new ResizeObserver(() => syncScrollEdges());
    observer.observe(el);
    return () => observer.disconnect();
  }, [syncScrollEdges]);

  /**
   * Content width of everything that shares the resting single line with the
   * field: the picker / thinking-depth / send group. This must be the sum of
   * the children, NOT `controls.offsetWidth`: in the expanded layout the
   * wrapper spans the whole row, so reading its own width would make the
   * reference width collapse to a few pixels and the composer could never
   * return to one line.
   */
  const composerControlsWidth = useCallback(() => {
    const controls = composerControlsRef.current;
    if (!controls) return 0;
    const items = Array.from(controls.children) as HTMLElement[];
    return (
      items.reduce((sum, item) => sum + item.getBoundingClientRect().width, 0) +
      Math.max(0, items.length - 1) * 6
    );
  }, []);

  /**
   * Grow the composer and decide whether it has outgrown the single-line
   * layout. Measurement happens on a hidden mirror textarea at a FIXED
   * reference width — the width the live textarea has in the single-line
   * layout (row width minus the plan switch and the controls group minus the
   * gaps) — regardless of
   * which layout is currently painted. That keeps the decision stable (no
   * oscillation) and, because the live textarea is never reset to `height:
   * auto`, lets CSS animate its height smoothly between states.
   */
  const measureComposer = useCallback(() => {
    const mirror = measureRef.current;
    const el = textareaRef.current;
    const row = inputRowRef.current;
    if (!mirror || !el || !row) return;

    const referenceWidth = Math.max(1, row.getBoundingClientRect().width - composerControlsWidth() - 6);
    mirror.style.width = `${referenceWidth}px`;
    // Force a synchronous reflow so `scrollHeight` reflects the new width.
    const measuredHeight = mirror.scrollHeight;

    // Read geometry from the mirror, which always carries the BASE `.chat-input`
    // frame (1px border). Reading the live field would report `border: 0` while
    // it is expanded and under-size the height just before it collapses back,
    // clipping the last line.
    const style = window.getComputedStyle(mirror);
    const lineHeight = Number.parseFloat(style.lineHeight) || 21;
    const padding =
      Number.parseFloat(style.paddingTop) + Number.parseFloat(style.paddingBottom);
    // scrollHeight is content + padding (border excluded), so this is the
    // number of rendered text lines at the reference width.
    const lines = (measuredHeight - padding) / lineHeight;
    // box-sizing is border-box, so the height we write must include the frame
    // or the tail of the last line gets clipped in the single-line state.
    const border =
      Number.parseFloat(style.borderTopWidth) + Number.parseFloat(style.borderBottomWidth);

    el.style.height = `${Math.min(measuredHeight + border, 140)}px`;
    setComposerMultiline(lines > 1.5);
  }, [composerControlsWidth]);

  useLayoutEffect(() => {
    measureComposer();
  }, [input, measureComposer]);

  // The wrap count depends on the available width, so a window resize (or a
  // model with a longer name widening the picker) must re-measure. Compare the
  // controls' *content* width (stable in both layouts), not the wrapper's width
  // — the latter jumps to the full row width in the expanded layout.
  useLayoutEffect(() => {
    const row = inputRowRef.current;
    const controls = composerControlsRef.current;
    if (!row || !controls) return;
    let lastRow = row.getBoundingClientRect().width;
    let lastControls = composerControlsWidth();
    const observer = new ResizeObserver(() => {
      const rowWidth = row.getBoundingClientRect().width;
      const controlsWidth = composerControlsWidth();
      if (
        Math.abs(rowWidth - lastRow) < 1 &&
        Math.abs(controlsWidth - lastControls) < 1
      ) return;
      lastRow = rowWidth;
      lastControls = controlsWidth;
      measureComposer();
    });
    observer.observe(row);
    Array.from(controls.children).forEach((child) => observer.observe(child));
    return () => observer.disconnect();
  }, [measureComposer, composerControlsWidth]);

  useEffect(() => {
    const unlisten = listen<{
      prompt_tokens: number;
      completion_tokens: number;
      total_tokens?: number;
      max_tokens?: number;
      usage_ratio?: number;
      cached_tokens?: number;
      hit_ratio?: number;
      reasoning_ms?: number;
      session_id?: string | null;
    }>("chat-usage", (e) => {
      // A winding-down turn must not attribute its usage to another
      // conversation the user already switched to. No session context (null)
      // passes — those callers have no leak surface.
      if (e.payload.session_id && e.payload.session_id !== sessionIdRef.current) return;
      // Multi-session: a background conversation's usage is accumulated by
      // its driver for the stored row, never by the visible transcript.
      if (e.payload.session_id && driversRef.current.has(e.payload.session_id)) return;
      // The reply footer's per-turn totals: only an active turn has a record
      // to add to (a late chunk of a winding-down turn is dropped with it).
      const turnStats = turnStatsRef.current;
      if (turnStats) {
        turnStats.prompt += e.payload.prompt_tokens;
        turnStats.completion += e.payload.completion_tokens;
        turnStats.total +=
          e.payload.total_tokens ?? e.payload.prompt_tokens + e.payload.completion_tokens;
        if (e.payload.cached_tokens !== undefined) {
          turnStats.cached += e.payload.cached_tokens;
          turnStats.cache_reported = true;
        }
        // Measured by the backend per request: the thinking phase of the rounds
        // that reasoned. Summed, it is what the thinking card prints once the
        // turn is over — including after the conversation is reloaded.
        if (e.payload.reasoning_ms !== undefined) {
          turnStats.reasoning_ms += e.payload.reasoning_ms;
          turnStats.reasoning_reported = true;
        }
      }
      // This request's token figures are known from here on: the composer band
      // stops reporting a pending gauge and carries the real ratio.
      setUsageReady(true);
      setUsage((prevUsage) => {
        // If this is the first usage data, return it as-is
        if (!prevUsage) return e.payload;

        // Accumulate token counts within the same session
        // (for session history), but preserve current request's max_tokens and usage_ratio
        const prevTotal = prevUsage.total_tokens ?? prevUsage.prompt_tokens + prevUsage.completion_tokens;
        const currentTotal = e.payload.total_tokens ?? e.payload.prompt_tokens + e.payload.completion_tokens;

        return {
          // Accumulated token counts for session history display
          prompt_tokens: prevUsage.prompt_tokens + e.payload.prompt_tokens,
          completion_tokens: prevUsage.completion_tokens + e.payload.completion_tokens,
          total_tokens: prevTotal + currentTotal,
          // Keep the current request's max_tokens for ratio calculation (not accumulated)
          max_tokens: e.payload.max_tokens ?? prevUsage.max_tokens,
          // Keep the current request's usage_ratio (not accumulated)
          // This correctly reflects the current request's token usage within its max_tokens limit
          usage_ratio: e.payload.usage_ratio,
          // Accumulated cache savings, plus the current request's hit ratio
          // (like usage_ratio, hit_ratio describes this request only). It is
          // overwritten, never kept from the previous request: an endpoint
          // without cache reporting must drop the stale figure instead of
          // keeping the last provider's hit rate in the tooltip.
          cached_tokens: (prevUsage.cached_tokens ?? 0) + (e.payload.cached_tokens ?? 0),
          hit_ratio: e.payload.hit_ratio,
        };
      });
    });
    return () => {
      unlisten.then((fn) => fn());
    };
  }, []);

  // ── Multi-session: running-turn registry ─────────────────────────────────
  // The backend publishes a session's turn start/finish (`turn-state`). The
  // map is authoritative for the History panel's running badges and for
  // whether the visible session's composer switches to its injection mode.
  //
  // The driver host is shared by the handoff path and the reload re-attach
  // path below; the hooks close over refs and setters, never stale state.
  const driverHost = useMemo(() => ({
    translate: (key: string, vars?: Record<string, unknown>) =>
      t(key as never, vars as never),
    notifySettled: (sid: string, ok: boolean, body: string) => {
      notifyTurnSettled(ok, body, notifyWhenHiddenRef.current, sid);
    },
    notifyBlocked: (sid: string, title: string, body: string, kind: string, card?: GateCard) => {
      // A background conversation's ask is never on screen: the card is the
      // only channel that reaches the user, so it fires even while focused.
      notifyTurnBlocked(title, body, kind, sid, notifyWhenHiddenRef.current, {
        force: true,
        card,
      });
    },
    onUndelivered: (sid: string, items: { text: string }[]) => {
      setPendingAutoPrompts((prev) => [
        ...prev,
        ...items.map((item) => ({ text: item.text, session_id: sid })),
      ]);
    },
    // The driver only reports: the record is app-level and keyed by its own
    // `session_id`, so it survives the handoff without being copied around.
    onConfirm: (sid: string, payload: ConfirmRequest | null) => {
      setPendingConfirms((current) =>
        putGate(current, gateKey(payload?.session_id, sid), payload),
      );
    },
  }), [t]);

  /** Drop one session's "running" bookkeeping (the turn behind it is gone). */
  const dropRunningSession = useCallback((sid: string) => {
    setRunningSessions((prev) => {
      if (!prev[sid]) return prev;
      const next = { ...prev };
      delete next[sid];
      return next;
    });
  }, []);

  /**
   * Conversation → the turn id the user pressed Stop on.
   *
   * Stop ends the turn for this window at the click, but the backend keeps the
   * turn published until it unwinds, and a reconcile asked *before* the click
   * still names it. Without this mark the merge would hand the turn straight
   * back — restoring a badge whose clock counts through a turn the user already
   * ended. A mark is forgotten as soon as the backend stops listing that very
   * turn id (`pruneStoppedTurns`), so it can never hide a newer turn.
   */
  const stoppedTurnsRef = useRef(new Map<string, string>());

  /** Remember a user-initiated stop so no sweep can resurrect its badge. */
  const markTurnStopped = useCallback(
    (sid: string, turnId: string | null | undefined) => {
      if (turnId) stoppedTurnsRef.current.set(sid, turnId);
    },
    []
  );

  /** Make `driver` the owner of `sid`'s turn for the rest of its life. */
  const wireDriver = useCallback(
    (sid: string, driver: BackgroundTurnDriver) => {
      driversRef.current.set(sid, driver);
      driver.onSettled(() => {
        driversRef.current.delete(sid);
        // The turn is over, so its gate is gone with it (the backend answers
        // any pending approval as "not confirmed" when the turn ends).
        setPendingConfirms((current) => putGate(current, sid, null));
        setPendingAsks((current) => putGate(current, sid, null));
        // The turn is over, so the badge must not wait for an event that may
        // already have been missed. A newer turn of the same session keeps its
        // own entry: the ids have to agree.
        setRunningSessions((prev) => {
          if (prev[sid]?.turn_id !== driver.turnId) return prev;
          const next = { ...prev };
          delete next[sid];
          return next;
        });
        bumpDrivers();
      });
      // Deliberately no `onTranscript → bumpDrivers` here: a driver's token
      // stream must never re-render this window. The conversation the user is
      // watching mirrors it through its own subscription (the driver-visible
      // effect), and every other conversation needs nothing rendered at all.
      bumpDrivers();
    },
    [bumpDrivers]
  );

  /**
   * Hand a conversation back when the turn a driver was armed for never
   * started.
   *
   * The driver was armed before the request so no token could be missed; a
   * refused turn is the one case where there was nothing to miss, and leaving
   * the driver in `driversRef` would make this window believe the conversation
   * is busy and block the retry for good.
   */
  const unwireDriver = useCallback(
    (sid: string, driver: BackgroundTurnDriver) => {
      driver.dispose();
      if (driversRef.current.get(sid) === driver) driversRef.current.delete(sid);
      dropRunningSession(sid);
      setPendingConfirms((current) => putGate(current, sid, null));
      setPendingAsks((current) => putGate(current, sid, null));
      bumpDrivers();
    },
    [bumpDrivers, dropRunningSession]
  );

  /** In-flight attaches, so a switch and a sweep never build two drivers. */
  const attachingRef = useRef(new Map<string, Promise<BackgroundTurnDriver | null>>());

  /**
   * Give `sid`'s running turn an owner in this webview, or report that it is
   * over.
   *
   * `null` means the backend runs no turn for that session any more — the
   * caller shows the persisted transcript and the stale badge is dropped here.
   * A turn the foreground still streams is never taken over: its ownership wins.
   */
  const ensureDriverFor = useCallback(
    (sid: string): Promise<BackgroundTurnDriver | null> => {
      const inFlight = attachingRef.current.get(sid);
      if (inFlight) return inFlight;
      const task = (async () => {
        const existing = driversRef.current.get(sid);
        if (existing && !existing.isSettled()) return existing;
        if (sid === sessionIdRef.current && streamingRef.current) return null;
        const snapshot = await getTurnSnapshot(sid).catch(() => null);
        if (!snapshot) {
          dropRunningSession(sid);
          return null;
        }
        // Re-attaching after a reload is the only place this webview learns
        // what the turn runs with — no foreground write preceded it.
        if (snapshot.model) {
          sessionSettingsRef.current.set(sid, {
            model: snapshot.model,
            effort:
              snapshot.reasoning_effort ??
              sessionSettingsRef.current.get(sid)?.effort ??
              "",
          });
        }
        // A turn the user asked to stop *with a summary* is still running:
        // record it so the composer says "summarizing" instead of offering the
        // same choice again (the backend answers the repeated request, but the
        // button would look like nothing happened).
        if (snapshot.stop_summary_requested) {
          setSummaryStopSessions((current) => {
            if (current.has(sid)) return current;
            const next = new Set(current);
            next.add(sid);
            return next;
          });
        }
        try {
          const rows = await loadSessionMessages(sid).catch(
            () => [] as Awaited<ReturnType<typeof loadSessionMessages>>
          );
          const driver = await BackgroundTurnDriver.attach(
            driverHost,
            sid,
            snapshot,
            recordsToMessages(rows)
          );
          wireDriver(sid, driver);
          return driver;
        } catch (err) {
          console.error("Failed to attach to a running turn", err);
          return null;
        }
      })();
      attachingRef.current.set(sid, task);
      void task.finally(() => attachingRef.current.delete(sid)).catch(() => {});
      return task;
    },
    [driverHost, wireDriver, dropRunningSession]
  );

  const disarmForegroundAbandon = useCallback(() => {
    if (abandonTimerRef.current !== null) {
      window.clearTimeout(abandonTimerRef.current);
      abandonTimerRef.current = null;
    }
  }, []);

  /**
   * Settle the visible turn when the backend has really lost it.
   *
   * A foreground turn is owned by this webview — a driver never takes it over —
   * so its whole settle path is the one terminal `chat-done` / `chat-error` its
   * listener receives. That event can be lost: a webview reload dropped the
   * listener, a turn that unwound without announcing emitted none, a throttled
   * webview missed one. Nothing else clears `streaming` then — the composer
   * keeps showing Stop, no request is ever made again, and `ensureDriverFor`
   * refuses the session while `streaming` is set, so the usual heal could not
   * run either. One absence from the registry is not proof (the base is
   * unpublished a few milliseconds before its event reaches the webview), so
   * the check asks again after a grace period, by turn id.
   */
  const armForegroundAbandon = useCallback(
    (turnId: string) => {
      if (abandonTimerRef.current !== null) return;
      abandonTimerRef.current = window.setTimeout(() => {
        abandonTimerRef.current = null;
        void (async () => {
          if (!streamingRef.current || currentTurnIdRef.current !== turnId) return;
          const snapshot = await getTurnSnapshot(sessionIdRef.current).catch(() => null);
          if (snapshot?.turn_id === turnId) return;
          const abandon = abandonTurnRef.current;
          if (!abandon) return;
          console.warn("turn ended without a terminal event, settling it locally", turnId);
          abandon(t("app.turnLostEvent"));
        })();
      }, 8000);
    },
    [t]
  );

  /**
   * Make the local turn bookkeeping agree with the backend, the only authority
   * on what still runs.
   *
   * A `turn-state` event can be missed — the listener registers
   * asynchronously, a webview reload drops it, a driver was subscribed after
   * the turn had ended — and nothing else ever cleared the entry. The session
   * then stayed "running" forever: a badge in History, no output, and a Stop
   * that cancelled a turn nobody was listening to.
   */
  const reconcileTurns = useCallback(async () => {
    if (reconcilingRef.current) return;
    reconcilingRef.current = true;
    // A turn that starts while the list is in flight must survive the merge.
    const askedAt = Date.now();
    try {
      const turns = await listActiveTurns();
      const live = new Map(turns.map((turn) => [turn.session_id, turn]));
      // Whatever still runs is authoritative for its session's settings — this
      // is the path that recovers them after a webview reload, when neither the
      // foreground write nor the `turn-state` listener saw the turn start.
      for (const turn of turns) {
        if (!turn.model) continue;
        sessionSettingsRef.current.set(turn.session_id, {
          model: turn.model,
          effort:
            turn.reasoning_effort ??
            sessionSettingsRef.current.get(turn.session_id)?.effort ??
            "",
        });
      }
      // Prune before merging: a stop the backend has also forgotten must not be
      // carried into the merge below, and the ref must not grow by one entry
      // per stopped turn.
      const stopped = stoppedTurnsRef.current;
      stoppedTurnsRef.current = pruneStoppedTurns(stopped, turns);
      setRunningSessions((prev) => mergeRunningSessions(prev, turns, askedAt, stopped));
      // The visible session's turn has no driver, so a terminal event that was
      // lost leaves it streaming with nothing behind it. Same rule as the
      // drivers get: absent from the registry (re-checked after a grace
      // period) means the turn is gone and this webview must settle it.
      const foregroundTurnId = currentTurnIdRef.current;
      if (streamingRef.current && foregroundTurnId) {
        const visible = live.get(sessionIdRef.current);
        if (!visible || visible.turn_id !== foregroundTurnId) {
          armForegroundAbandon(foregroundTurnId);
        } else {
          disarmForegroundAbandon();
        }
      }
      // A driver whose turn the backend no longer runs can never receive its
      // terminal event: settle it so its reply is persisted and the composer
      // returns from Stop to Send. A driver that just heard from its turn is
      // left alone — a turn waiting on a tool is quiet for a while.
      for (const [sid, driver] of [...driversRef.current]) {
        const info = live.get(sid);
        if (info && info.turn_id === driver.turnId) continue;
        if (driver.idleFor() < 8000) continue;
        // Not `stopped`: the user never pressed Stop, the app lost the turn's
        // terminal event. The row says so, and keeps the reply it does have.
        driver.settleExternally("interrupted");
      }
      // …and a running turn nobody drives gets a driver, so switching to it
      // shows the live output with a working Stop.
      for (const turn of turns) {
        if (driversRef.current.has(turn.session_id)) continue;
        await ensureDriverFor(turn.session_id);
      }
    } catch (err) {
      console.error("Failed to reconcile running turns", err);
    } finally {
      reconcilingRef.current = false;
    }
  }, [ensureDriverFor, armForegroundAbandon, disarmForegroundAbandon]);

  // The registry seed and the reload re-attach used to run in their own effect,
  // racing their own listener: a turn that ended between the snapshot and the
  // subscription lost its terminal event and kept its badge forever. Subscribe
  // first, then let the backend correct the bookkeeping (`reconcileTurns`).
  useEffect(() => {
    let unlisten: UnlistenFn | null = null;
    let cancelled = false;
    listen<{
      session_id: string;
      turn_id: string;
      running: boolean;
      started_at_ms: number;
      /** Model this turn was started with (frozen by the backend). */
      model?: string;
      /** Thinking depth it actually runs with; absent = provider default. */
      reasoning_effort?: string | null;
    }>("turn-state", (e) => {
      const { session_id, turn_id, running, started_at_ms, model, reasoning_effort } = e.payload;
      if (!session_id) return;
      if (running) {
        // A `turn-state` that was already on its way when the user pressed Stop
        // must not publish the turn again: the badge, its clock and the Stop
        // button were dropped by that click.
        if (stoppedTurnsRef.current.get(session_id) === turn_id) return;
        // The backend owns this turn's identity, so its model wins over
        // whatever this webview has selected: remember it for the switch back
        // (the foreground wrote the same pair at send time; this refines it
        // with the frozen depth, which the per-model config cannot know).
        const previous = sessionSettingsRef.current.get(session_id);
        if (model) {
          sessionSettingsRef.current.set(session_id, {
            model,
            effort: reasoning_effort ?? previous?.effort ?? "",
          });
        }
        setRunningSessions((prev) => ({
          ...prev,
          [session_id]: {
            turn_id,
            started_at_ms,
            model: model ?? prev[session_id]?.model,
            effort: reasoning_effort ?? prev[session_id]?.effort,
          },
        }));
        // The visible conversation's turn started somewhere else — a plugin's
        // `chat.send`, or this window after a reload. The user is looking at
        // it, so it streams: attach the same driver a notification-card open
        // would. `ensureDriverFor` answers null when this webview owns the
        // foreground stream, and the stopped-turn guard above already
        // returned, so neither case reaches here.
        if (session_id === sessionIdRef.current) void ensureDriverFor(session_id);
        return;
      }
      setRunningSessions((prev) => {
        if (prev[session_id]?.turn_id !== turn_id) return prev;
        const next = { ...prev };
        delete next[session_id];
        return next;
      });
    })
      .then((fn) => {
        if (cancelled) {
          fn();
          return;
        }
        unlisten = fn;
        // No end can slip by now: take the authoritative list and re-attach
        // whatever kept running through the reload.
        void reconcileTurns();
      })
      .catch(console.error);
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [reconcileTurns, ensureDriverFor]);

  // Coming back to the window is the cheapest moment to re-check: everything
  // that happened while the webview was throttled (or the machine asleep) is in
  // that snapshot.
  useEffect(() => {
    const sweep = () => void reconcileTurns();
    const onVisibility = () => {
      if (document.visibilityState === "visible") sweep();
    };
    window.addEventListener("focus", sweep);
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      window.removeEventListener("focus", sweep);
      document.removeEventListener("visibilitychange", onVisibility);
    };
  }, [reconcileTurns]);

  // A foreground turn that lost its terminal event looks exactly like a slow
  // one (a tool can take minutes), so the sweep also runs on its own while a
  // turn streams: waiting for focus, mount or a session switch would leave the
  // composer stuck on Stop until the user clicked something — and if the user
  // is watching a turn that will never answer, that click is the only thing
  // that could have helped.
  useEffect(() => {
    if (!streaming) return;
    const id = window.setInterval(() => void reconcileTurns(), 10000);
    return () => window.clearInterval(id);
  }, [streaming, reconcileTurns]);

  // …and the same for a conversation nobody is looking at. Nothing else would
  // ever notice that a background turn lost its terminal event: no focus, no
  // switch, no mount is coming for a chat that is not on screen, so its reply
  // would stay half-written and its badge lit until the user happened to click
  // it. Slow on purpose — a driver's own events keep it off this path, and a
  // turn waiting on a tool is quiet for minutes by design.
  const anyTurnRunning = Object.keys(runningSessions).length > 0;
  useEffect(() => {
    if (!anyTurnRunning || streaming) return;
    const id = window.setInterval(() => void reconcileTurns(), 30000);
    return () => window.clearInterval(id);
  }, [anyTurnRunning, streaming, reconcileTurns]);

  // Peer presence: what the OTHER conversations are doing to this workspace's
  // files. There is no event to subscribe to — a write guard lives for
  // milliseconds and `turn-state` carries nothing about paths — so the History
  // panel polls for it while it is open, the one place a badge is read. The
  // interval is slow on purpose: a peer's file work is a minutes-scale fact,
  // and this must cost nothing when nobody is looking.
  useEffect(() => {
    if (sidebar !== "history") return;
    let cancelled = false;
    const load = async () => {
      try {
        const rows = await listSessionActivity(sessionIdRef.current);
        if (cancelled) return;
        setSessionActivity(Object.fromEntries(rows.map((row) => [row.session_id, row])));
      } catch (error) {
        console.error(error);
      }
    };
    void load();
    const id = window.setInterval(() => void load(), 5000);
    return () => {
      cancelled = true;
      window.clearInterval(id);
    };
  }, [sidebar]);

  // Context menu is now allowed so users can right-click to copy/paste.

  useEffect(() => {
    const panelScrollableSelector = [
      ".messages",
      ".history-list",
      ".settings-body",
      ".skills-list",
      ".skill-editor",
      ".tools-list",
      ".agents-list",
      ".agent-editor",
      ".mcp-list",
      ".mcp-form",
    ].join(", ");
    const hideDelayMs = 900;
    const minVisibleMs = 260;
    const minScrollDelta = 5;
    const hideTimers = new Map<HTMLElement, number>();
    const lastShownAt = new Map<HTMLElement, number>();
    const lastScrollTop = new Map<HTMLElement, number>();

    const hideScrollbar = (el: HTMLElement) => {
      el.classList.remove("scrolling-active");
      hideTimers.delete(el);
      lastShownAt.delete(el);
    };

    const scheduleHide = (el: HTMLElement) => {
      const existingTimer = hideTimers.get(el);
      if (existingTimer !== undefined) {
        window.clearTimeout(existingTimer);
      }

      const nextTimer = window.setTimeout(() => {
        const shownAt = lastShownAt.get(el) ?? Date.now();
        const elapsed = Date.now() - shownAt;
        if (elapsed < minVisibleMs) {
          const holdTimer = window.setTimeout(() => hideScrollbar(el), minVisibleMs - elapsed);
          hideTimers.set(el, holdTimer);
          return;
        }
        hideScrollbar(el);
      }, hideDelayMs);

      hideTimers.set(el, nextTimer);
    };

    const handlePanelScroll = (event: Event) => {
      const target = event.target;
      if (!(target instanceof HTMLElement)) return;
      if (!target.matches(panelScrollableSelector)) return;
      if (target.scrollHeight <= target.clientHeight) return;

      const previousTop = lastScrollTop.get(target) ?? target.scrollTop;
      const delta = Math.abs(target.scrollTop - previousTop);
      lastScrollTop.set(target, target.scrollTop);

      // The transcript pins itself to the newest content while a reply
      // streams. That follow is not the user scrolling, so it never reveals
      // the bar — only a real wheel / drag (a position the effect did not
      // write) counts as activity. The marker belongs to `.messages` alone,
      // so a panel scrolling first cannot swallow it.
      if (target === messagesRef.current) {
        const programmaticTop = programmaticScrollRef.current;
        programmaticScrollRef.current = null;
        if (programmaticTop !== null && Math.abs(target.scrollTop - programmaticTop) < 2) {
          return;
        }
      }

      const isActive = target.classList.contains("scrolling-active");
      if (!isActive && delta < minScrollDelta) return;

      if (!isActive) {
        target.classList.add("scrolling-active");
        lastShownAt.set(target, Date.now());
      }

      scheduleHide(target);
    };

    document.addEventListener("scroll", handlePanelScroll, true);
    return () => {
      document.removeEventListener("scroll", handlePanelScroll, true);
      hideTimers.forEach((timerId) => window.clearTimeout(timerId));
      hideTimers.clear();
      lastShownAt.clear();
      lastScrollTop.clear();
    };
  }, []);

  // A workspace switch swaps the whole workspace-scoped state: config reload,
  // skill status (the previous workspace's selection must not leak into the
  // new one), and the database that backs the history sidebar. The transcript
  // belongs to the workspace it was written in, so the switch also lands on a
  // fresh session: the old session id lives in the other workspace's database,
  // and reusing it would save the next message there under a foreign id while
  // the request still carried the stale transcript as context.
  useEffect(() => {
    const unlisten = listen<string>("workspace-changed", async () => {
      try {
        resetConversation();
        // The draft can carry `@file` mentions that resolve in the workspace
        // being left — always clear it, and close the popups it opened, the
        // same way sending does. The pending timer hand-off notices point at
        // the old workspace's session too.
        setInput("");
        setMentionState({ open: false, query: "", start: 0 });
        setSlashState({ open: false, query: "", start: 0 });
        setTimerNotice(null);
        setPendingAutoPrompts([]);
        await applyConfigToUi();
        await loadSkillStatus();
        setHistoryRefreshKey((key) => key + 1);
      } catch (err) {
        console.error(err);
      }
    });
    return () => {
      unlisten.then((fn) => fn());
    };
  }, [applyConfigToUi, loadSkillStatus, resetConversation]);

  // The silent maintenance turn (the empty-state nap face) has its own event
  // stream — never `chat-*` — so a maintenance finish cannot settle a real chat
  // reply. `get_..._state` restores the napping face after a webview reload;
  // `dreamEventSeenRef` keeps a late query from reviving a run that already
  // reported its terminal state.
  useEffect(() => {
    const unlisten = onEvolutionMaintenanceState((state) => {
      dreamEventSeenRef.current = true;
      if (state.running) {
        setDreamState("running");
        setDreamResult(null);
        setDreamProgress((previous) => ({
          phase: state.phase ?? previous?.phase ?? "inventory",
          round: state.round ?? previous?.round ?? 1,
          toolCalls: state.toolCalls ?? previous?.toolCalls ?? 0,
        }));
        return;
      }
      setDreamState("idle");
      setDreamProgress(null);
      setDreamResult(
        state.outcome === "done" && state.summary?.trim()
          ? state.summary.trim()
          : null,
      );
      if (state.outcome === "error" && state.error) {
        setError(t("app.dream.failed", { error: state.error }), "warning");
      }
    });
    getEvolutionMaintenanceState()
      .then((running) => {
        if (running && !dreamEventSeenRef.current) {
          setDreamState("running");
          setDreamProgress({ phase: "inventory", round: 1, toolCalls: 0 });
        }
      })
      .catch(console.error);
    return () => {
      unlisten.then((fn) => fn());
    };
  }, [setError, t]);

  // Pending review count shown in the empty state: turns queued since the last
  // completed maintenance pass. Refreshed when the mode turns on, when the
  // empty state is shown again, and when a pass finishes (which drains it).
  useEffect(() => {
    if (!selfEvolutionMode || messages.length !== 0) {
      setReviewPending(0);
      return;
    }
    let cancelled = false;
    getReviewQueueCount()
      .then((count) => {
        if (!cancelled) setReviewPending(count);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [selfEvolutionMode, dreamState, messages.length]);

  // Rotate the empty-state feature tip while the home page is idle: slide the
  // current one downward, then mount a new random one that slides in from above.
  // Paused during a nap or while a result bubble is read; nothing is scheduled
  // for a non-empty chat, and both timers are cleared on every state change.
  useEffect(() => {
    if (messages.length !== 0 || dreamState !== "idle" || dreamResult) return;
    setTipPhase("in");
    let swapTimer: number | undefined;
    const timer = window.setInterval(() => {
      setTipPhase("out");
      swapTimer = window.setTimeout(() => {
        setTipIndex((current) => {
          if (EMPTY_TIP_KEYS.length < 2) return current;
          let next = current;
          while (next === current) {
            next = Math.floor(Math.random() * EMPTY_TIP_KEYS.length);
          }
          return next;
        });
        setTipPhase("in");
      }, EMPTY_TIP_SWAP_MS);
    }, EMPTY_TIP_INTERVAL_MS);
    return () => {
      window.clearInterval(timer);
      if (swapTimer !== undefined) window.clearTimeout(swapTimer);
    };
  }, [messages.length, dreamState, dreamResult]);

  // The empty-state face: the pointer glance and the random idle actions (a
  // look around, a smile). Both drive the SVG directly, so the whole driver
  // lives in `hooks/useRabbitIdle.ts` — `selfEvolutionMode` is its
  // `remountKey` because it decides *which* branch owns the SVG: the
  // `<div>` → `<button>` swap remounts the face.
  useRabbitIdle({
    hostRef: hopFaceRef,
    active: messages.length === 0 && dreamState !== "running",
    remountKey: selfEvolutionMode,
  });

  useEffect(() => {
    const unlisteners: Promise<() => void>[] = [];
    unlisteners.push(
      listen<MarkdownEditPayload>("markdown-edit-open", (event) => {
        const opened = event.payload.content ?? "";
        setMarkdownPath(event.payload.path);
        setMarkdownDraft(opened);
        setMarkdownHasContent(Boolean(opened.trim()));
        setMarkdownEditorKey((n) => n + 1);
        setMarkdownEditorOpen(true);
      }),
      listen<string>("markdown-edit-error", (event) => {
        setError(event.payload);
      })
    );

    return () => {
      unlisteners.forEach((p) => p.then((fn) => fn()));
    };
  }, []);

  // Risky-command approvals. One event, one record, one gate: the payload says
  // which conversation is blocked, and `gateKind` decides whether this window
  // shows it or only badges it. The risk report of *this* command travels
  // inside the payload (`risk`), so the dialog can never display another
  // command's score.
  useEffect(() => {
    const unlisten = listen<ConfirmRequest>("confirm-required", (e) => {
      const payload = e.payload;
      // Multi-session: a background conversation's approval is mirrored into
      // the app state by its driver (which also notifies). Answering it from
      // the global listener as well would double-report the notification.
      if (payload.session_id && driversRef.current.has(payload.session_id)) return;
      // The turn is blocked either way — a foreground ask or a background one
      // the user is not looking at — so the notification follows the same
      // rule as the ask form: cue a user who cannot see the card.
      // The card speaks for the conversation the approval belongs to (this one
      // when the payload names none), and a click opens exactly that one.
      const askSession = payload.session_id ?? sessionIdRef.current;
      notifyTurnBlocked(
        t("app.notify.confirmTitle"),
        payload.reason || payload.code.split("\n")[0] || "",
        "confirm",
        askSession,
        notifyWhenHiddenRef.current,
        {
          force: askSession !== sessionIdRef.current,
          // Allow / deny ride on the card itself; a sudo ask stays
          // click-to-open (the password is typed in the dialog).
          card: confirmCard(payload, {
            allow: t("app.confirm.allow"),
            deny: t("app.confirm.deny"),
          }),
        },
      );
      // Filed under the conversation it blocks, so another chat's open gate
      // is never overwritten by this one.
      setPendingConfirms((current) =>
        putGate(current, gateKey(payload.session_id, sessionIdRef.current), payload),
      );
      // The call that is asking is blocked on this card, not busy: say
      // "waiting for approval" on its row. Only this conversation's rows live
      // in `currentToolCallsRef`, so a card belonging to a background driver
      // is left to that driver's own rows.
      const callId = payload.call_id ?? undefined;
      if (callId && (payload.session_id ?? sessionIdRef.current) === sessionIdRef.current) {
        confirmCallIdsRef.current.set(payload.request_id, callId);
        markToolCallStatus(callId, "waiting");
      }
    });
    return () => {
      unlisten.then((fn) => fn());
    };
  }, []);

  // Pending `todos ask` form: announced by the `todo-ask` event while a tool
  // call waits for the user's answers. The payload carries its conversation,
  // and the form is routed exactly like an approval: visible only in that
  // chat, a badge plus one notification everywhere else. The form itself is
  // what unblocks the turn, so it is never dropped on a session switch — it
  // waits for the backend's own close (timeout, Stop, or the answer).
  // On mount the still-open form is fetched, so a webview reload restores it
  // instead of leaving the assistant waiting on something invisible.
  useEffect(() => {
    const unlisten = listen<TodoAskRequest>("todo-ask", (e) => {
      setPendingAsks((current) =>
        putGate(current, gateKey(e.payload.session_id, sessionIdRef.current), e.payload),
      );
      // The form blocks the turn until answered — cue a user who is not
      // looking at the app, or who is reading another conversation. The
      // mount-time `getPendingTodoAsk()` restore below deliberately stays
      // silent: a reload means the user is here.
      const askSession = e.payload.session_id ?? sessionIdRef.current;
      notifyTurnBlocked(
        t("app.notify.askTitle"),
        e.payload.questions[0]?.title || e.payload.topic || "",
        "ask",
        askSession,
        notifyWhenHiddenRef.current,
        {
          force: askSession !== sessionIdRef.current,
          // A single question whose options fit the card's row is answered
          // from the card; anything else opens the form.
          card: askCard(e.payload),
        },
      );
    });
    // The backend closes the form on timeout, Stop, or a reply that arrived
    // from another window — clear any copy that is still showing it. The
    // answering window already cleared its own.
    const unlistenClosed = listen<{ request_id: string; session_id?: string }>("todo-ask-closed", (e) => {
      setPendingAsks((current) => dropGate(current, e.payload.request_id));
    });
    // The approval slot is the only truth: whoever ends the wait (a click, a
    // second window, the 15-minute ceiling, a cancelled turn) the backend closes it
    // and the card here goes with it.
    const unlistenConfirmClosed = listen<{ request_id: string; session_id?: string }>("confirm-closed", (e) => {
      setPendingConfirms((current) => dropGate(current, e.payload.request_id));
      // The wait is over: the call runs now, or it was refused (a refusal
      // arrives as a failed `done`, which settles the row by itself). Only a
      // row that is still `waiting` goes back to running, so a `done` that
      // overtook this event cannot be undone.
      const callId = confirmCallIdsRef.current.get(e.payload.request_id);
      if (callId) {
        confirmCallIdsRef.current.delete(e.payload.request_id);
        markToolCallStatus(callId, "running", "waiting");
      }
    });
    getPendingTodoAsks()
      .then((pending) => {
        if (pending.length > 0) {
          // Merge, live entries winning: an ask that arrived while the fetch
          // was in flight is newer than the one it reports.
          setPendingAsks((current) => ({
            ...gatesBySession(pending, sessionIdRef.current),
            ...current,
          }));
        }
      })
      .catch(() => {
        // No pending form (or the workspace is switching) — stay hidden.
      });
    getPendingConfirms()
      .then((pending) => {
        if (pending.length > 0) {
          setPendingConfirms((current) => ({
            ...gatesBySession(pending, sessionIdRef.current),
            ...current,
          }));
        }
      })
      .catch(() => {
        // No pending approval — nothing to restore.
      });
    return () => {
      unlisten.then((fn) => fn());
      unlistenClosed.then((fn) => fn());
      unlistenConfirmClosed.then((fn) => fn());
    };
  }, []);

  // ── Multi-session: driver-owned visible transcript ───────────────────────
  // Switching back to a conversation whose turn runs in a background driver
  // shows the driver's live transcript instead of the database snapshot; the
  // subscription streams its updates into the visible state until the turn
  // settles (the driver's `onSettled` handles the final commit).
  //
  // Two halves on purpose. Adopting a turn is a switch-sized event, so it may
  // reset the foreground machinery and the composer; mirroring its transcript
  // re-subscribes whenever the owner of the visible session changes, and must
  // never touch what the user is typing.
  //
  // (1) Adopt the turn: same resets a history load performs.
  useEffect(() => {
    const driver = driversRef.current.get(sessionId);
    if (!driver) return;
    // Adopt the live transcript with the same foreground resets a history
    // load performs: the driver owns this session's turn, so the foreground
    // machinery must not fight it.
    sessionIdRef.current = sessionId;
    setStreaming(false);
    setPendingRetryMessageId(null);
    setAgentStatuses({});
    hasRunningToolCallRef.current = false;
    currentAssistantMessageIdRef.current = null;
    currentToolCallsRef.current = [];
    pendingAgentTokensRef.current.clear();
    currentMbusIdRef.current = null;
    currentInjectionsRef.current = [];
    currentTurnIdRef.current = null;
    currentUserMsgIdRef.current = null;
    pendingTurnWriteRef.current = null;
    turnStatsRef.current = null;
    pendingInjectionsRef.current = driver.getPendingInjections();
    setPendingInjections(driver.getPendingInjections());
    // Per-session draft: the composer resumes what this conversation was
    // holding, not whatever the previous chat left in the box.
    setInput(composerDraftRef.current.get(sessionId) ?? "");
    followBottomRef.current = true;
  }, [sessionId]);

  // (2) Mirror its transcript — the only path a background turn has to this
  // conversation's screen. Re-subscribed on ownership changes only: the driver
  // coalesces its own notifications (see `EMIT_INTERVAL_MS`), so this is no
  // longer driven by the token rate.
  useEffect(() => {
    const driver = driversRef.current.get(sessionId);
    if (!driver) return;
    // The driver owns this transcript from here on (`utils/transcriptPage.ts`):
    // a live turn is short, always at the bottom, and every row of it is being
    // written right now — so it mounts whole.
    setMessages(driver.getMessages());
    // It was read complete when the driver attached, so nothing is above it.
    setHasEarlier(false);
    setPendingInjections(driver.getPendingInjections());
    return driver.onTranscript((next) => {
      setMessages(next);
      // Queued injections are driver state too: one appears (and is consumed)
      // without any render of its own.
      setPendingInjections(driver.getPendingInjections());
    });
  }, [sessionId, driversVersion]);

  // ── Multi-session: the visible conversation's own model settings ─────────
  // `selectedModel` is one value for the whole window, so a conversation whose
  // turn keeps running in the background used to be handed the model of
  // whichever conversation was edited last. Restore it on switch, and again
  // whenever a turn is published for the visible session (the reload path has
  // no other way to learn it). Functional update on purpose: the effect must
  // not re-fire on the user's own pick, so `selectedModel` stays out of the
  // dependency list. Precedence: `turnSettings.ts`.
  useEffect(() => {
    const live = runningSessions[sessionId];
    const target = pickTurnSettings(
      live?.model ? { model: live.model, effort: live.effort ?? "" } : undefined,
      sessionSettingsRef.current.get(sessionId),
      { model: "", effort: "" }
    );
    if (!target.model) return;
    setSelectedModel((prev) => (prev === target.model ? prev : target.model));
  }, [sessionId, runningSessions]);

  // ── Multi-session: the model a restored conversation was started with ────
  // After a restart nothing in this window knows it — the picker is per-window
  // state and `turnSettings.ts` records live in memory — so it would fall back
  // to the global default and the backend would read the very next turn as a
  // mid-session switch (refused under the pin, compensated by a compression
  // without it). Unpinned this is consulted only while the window has no pick of
  // its own, because a model chosen here is newer than the recorded one and stays
  // authoritative — it is exactly the switch the backend compacts for. Pinned,
  // the recorded model always wins, since the next request would refuse anything
  // else.
  useEffect(() => {
    // With the pin on the recorded model wins outright: a pick this window made
    // before the pin existed would only be refused by the next request, so the
    // picker is corrected to the model the conversation actually runs on.
    if (sessionSettingsRef.current.has(sessionId) && !pinModel) return;
    let cancelled = false;
    void getSessionModel(sessionId)
      .then((model) => {
        if (cancelled || !model) return;
        sessionSettingsRef.current.set(sessionId, {
          model,
          effort: sessionSettingsRef.current.get(sessionId)?.effort ?? "",
        });
        setSelectedModel((prev) => (prev === model ? prev : model));
      })
      .catch(() => {
        // A missing answer only means the conversation keeps the global model.
      });
    return () => {
      cancelled = true;
    };
  }, [sessionId, pinModel]);

  // ── Multi-session: the `#` sub-workspace a restored conversation works in ──
  // The composer's choice is per-window state, so a conversation reopened after
  // a restart has no other way to learn the folder its first send froze — and
  // without it the `@` list would offer the whole workspace again.
  useEffect(() => {
    let cancelled = false;
    void getSessionSubWorkspace(sessionId)
      .then((folder) => {
        if (cancelled) return;
        setPinnedSubWorkspace(folder ?? "");
      })
      .catch(() => {
        // A missing answer only means the conversation keeps the whole workspace.
      });
    void getSessionEmbeddedRoles(sessionId)
      .then((roles) => {
        if (cancelled) return;
        setSessionRoles(roles);
      })
      .catch(() => {
        // A missing answer only means no role was embedded.
      });
    return () => {
      cancelled = true;
    };
  }, [sessionId]);

  // ── Plan mode: the conversation's switch and its plan file ───────────────
  // Both are per-conversation state (`session_meta.plan_mode` +
  // `.data/plans/<session>.md`), so a switch reads them afresh and leaves the
  // overlay of the previous conversation behind.
  useEffect(() => {
    let cancelled = false;
    // Drop the previous conversation's mode / strip at once: the fetch below
    // answers for the new one, and until it does the old plan must not linger.
    setPlanMode(false);
    setPlanView(null);
    setPlanReview(null);
    void getSessionPlanMode(sessionId)
      .then((on) => {
        if (!cancelled) setPlanMode(on);
      })
      .catch(() => {
        // A missing answer only means the conversation keeps the mode off.
      });
    return () => {
      cancelled = true;
    };
  }, [sessionId]);

  // ── Research mode: the conversation's switch and its report file ─────────
  // Same per-conversation state as plan mode (`session_meta.research_mode` +
  // `.data/research/<session>.md`): a switch reads them afresh and leaves the
  // previous conversation's report behind.
  useEffect(() => {
    let cancelled = false;
    setResearchMode(false);
    setResearchView(null);
    setResearchOpen(false);
    void getSessionResearchMode(sessionId)
      .then((on) => {
        if (!cancelled) setResearchMode(on);
      })
      .catch(() => {
        // A missing answer only means the conversation keeps the mode off.
      });
    return () => {
      cancelled = true;
    };
  }, [sessionId]);

  // The plan file changes while a turn runs (the model calls `plan`) or when
  // a background turn settles in this conversation: refetch on the same
  // signals the transcript uses. The overlay keeps its own snapshot — a
  // backend update never rewrites what the user is typing.
  useEffect(() => {
    if (streaming) return;
    let cancelled = false;
    void getPlan(sessionId)
      .then((view) => {
        if (!cancelled) setPlanView(view);
      })
      .catch(() => {
        // Keep the last known summary.
      });
    return () => {
      cancelled = true;
    };
  }, [sessionId, streaming, driversVersion]);

  useEffect(() => {
    if (streaming) return;
    let cancelled = false;
    void getResearch(sessionId)
      .then((view) => {
        if (!cancelled) setResearchView(view);
      })
      .catch(() => {
        // Keep the last known report.
      });
    return () => {
      cancelled = true;
    };
  }, [sessionId, streaming, driversVersion]);

  useEffect(() => {
    const unlisten = listen<PlanUpdated>("plan-updated", (event) => {
      const payload = event.payload;
      if (!payload || payload.session_id !== sessionIdRef.current) return;
      setPlanView((prev) =>
        prev &&
        prev.path === payload.path &&
        prev.revision === payload.revision &&
        prev.lines === payload.lines &&
        prev.updated_at_ms === payload.updated_at_ms
          ? prev
          : {
              path: payload.path,
              // The summary refreshes on the next `getPlan`; until then keep
              // the content this window already showed (never blank the editor).
              content: prev?.path === payload.path ? prev.content : "",
              revision: payload.revision,
              lines: payload.lines,
              updated_at_ms: payload.updated_at_ms,
            },
      );
      void getPlan(payload.session_id)
        .then((view) => {
          if (view) setPlanView(view);
        })
        .catch(() => {
          // The summary from the event is enough for the strip.
        });
    });
    return () => {
      void unlisten.then((fn) => fn());
    };
  }, []);

  // The report file changes while a turn runs (the model calls `research`) or
  // when a background turn settles in this conversation. Monotonic: a stale
  // revision (out-of-order delivery, or a fetch that started earlier) never
  // rolls the open overlay back to a shorter report.
  useEffect(() => {
    const unlisten = listen<ResearchUpdated>("research-updated", (event) => {
      const payload = event.payload;
      if (!payload || payload.session_id !== sessionIdRef.current) return;
      setResearchView((prev) => {
        if (
          prev &&
          prev.path === payload.path &&
          payload.revision < prev.revision
        ) {
          return prev;
        }
        if (
          prev &&
          prev.path === payload.path &&
          prev.revision === payload.revision &&
          prev.lines === payload.lines &&
          prev.updated_at_ms === payload.updated_at_ms
        ) {
          return prev;
        }
        return {
          path: payload.path,
          // The content refreshes on the next `getResearch`; until then keep
          // what this window already showed (never blank the overlay).
          content: prev?.path === payload.path ? prev.content : "",
          revision: payload.revision,
          lines: payload.lines,
          updated_at_ms: payload.updated_at_ms,
        };
      });
      void getResearch(payload.session_id)
        .then((view) => {
          if (!view) return;
          setResearchView((prev) =>
            prev &&
            view.path === prev.path &&
            view.revision < prev.revision
              ? prev
              : view,
          );
        })
        .catch(() => {
          // The summary from the event is enough for the button.
        });
    });
    return () => {
      void unlisten.then((fn) => fn());
    };
  }, []);

  /**
   * Flip plan mode for the visible conversation. The backend is the source of
   * truth (it answers the stored value); the local flip is optimistic, so the
   * command answers at once, and reverts if the store refuses. A switch only
   * affects the *next* turn — the running turn keeps its frozen config.
   */
  const handleTogglePlanMode = useCallback(async () => {
    const next = !planMode;
    setPlanMode(next);
    try {
      if (next && researchMode) {
        // The two modes are mutually exclusive: plan mode's fixed read-only
        // tool set has no `research` tool.
        const off = await setSessionResearchMode(sessionId, false);
        setResearchMode(off);
      }
      const stored = await setSessionPlanMode(sessionId, next);
      setPlanMode(stored);
      setError(
        t(stored ? "app.slashMention.modeOn" : "app.slashMention.modeOff", {
          mode: t("app.planMode.toggle"),
        }),
        "info",
      );
    } catch (err) {
      setPlanMode(!next);
      setError(`Plan mode: ${String(err)}`);
    }
  }, [planMode, researchMode, sessionId, setError, t]);

  /**
   * Flip research mode for the visible conversation. Mirrors plan mode: the
   * backend answers the stored value, the local flip is optimistic and reverts
   * on refusal, and a switch only affects the *next* turn. Turning it on
   * leaves plan mode first (the modes are mutually exclusive).
   */
  const handleToggleResearchMode = useCallback(async () => {
    const next = !researchMode;
    setResearchMode(next);
    try {
      if (next && planMode) {
        const off = await setSessionPlanMode(sessionId, false);
        setPlanMode(off);
      }
      const stored = await setSessionResearchMode(sessionId, next);
      setResearchMode(stored);
      setError(
        t(stored ? "app.slashMention.modeOn" : "app.slashMention.modeOff", {
          mode: t("app.researchMode.toggle"),
        }),
        "info",
      );
    } catch (err) {
      setResearchMode(!next);
      setError(`Research mode: ${String(err)}`);
    }
  }, [planMode, researchMode, sessionId, setError, t]);

  /**
   * Run one built-in slash command (`slashCommands.ts`): the composer's
   * `/plan` and `/research` toggle the two per-conversation modes — the
   * commands are the trigger, there is no mode button in the composer.
   */
  const runBuiltinSlashCommand = useCallback(
    (name: string) => {
      if (name === "plan") void handleTogglePlanMode();
      else if (name === "research") void handleToggleResearchMode();
    },
    [handleTogglePlanMode, handleToggleResearchMode],
  );

  /** Open the review overlay on the freshest copy of the plan file. */
  const handleOpenPlan = useCallback(async () => {
    try {
      const view = (await getPlan(sessionId)) ?? planView;
      if (!view) return;
      setPlanView(view);
      setPlanReview(view);
    } catch (err) {
      setError(String(err));
    }
  }, [sessionId, planView, setError]);

  /**
   * The overlay's "submit edit & feedback": save the edited file, then send
   * the unified diff back as the next user message — the message is the diff
   * and nothing else (its `---`/`+++` header names the plan file, and the plan
   * mode prompt tells the model how to read it). It goes through the same
   * auto-prompt queue a fired timer uses, so it waits for the turn to settle.
   * Plan mode stays on — the model answers with a revised plan.
   */
  const handlePlanSubmit = useCallback(
    async (content: string): Promise<PlanSubmitResult> => {
      try {
        const outcome = await planSaveEdit(sessionId, content);
        const view = await getPlan(sessionId).catch(() => null);
        if (view) setPlanView(view);
        if (!outcome.changed || !outcome.diff) return { kind: "unchanged" };
        setPlanReview(null);
        setPendingAutoPrompts((prev) => [
          ...prev,
          { text: outcome.diff as string, session_id: sessionId },
        ]);
        return { kind: "sent" };
      } catch (err) {
        return { kind: "error", message: String(err) };
      }
    },
    [sessionId],
  );

  /**
   * The overlay's "start implementation": save any pending edit, leave plan
   * mode (so the next turn's frozen config carries the full tool set again)
   * and send the go-ahead prompt.
   */
  const handlePlanImplement = useCallback(
    async (content: string): Promise<PlanSubmitResult> => {
      try {
        const outcome = await planSaveEdit(sessionId, content);
        const view = await getPlan(sessionId).catch(() => null);
        if (view) setPlanView(view);
        await setSessionPlanMode(sessionId, false);
        setPlanMode(false);
        setPlanReview(null);
        setPendingAutoPrompts((prev) => [
          ...prev,
          {
            text: t("app.planMode.implementPrompt", {
              path: outcome.path,
              revision: outcome.revision,
            }),
            session_id: sessionId,
          },
        ]);
        return { kind: "sent" };
      } catch (err) {
        return { kind: "error", message: String(err) };
      }
    },
    [sessionId, t],
  );

  /** Open the report overlay on the freshest copy of the report file. */
  const handleOpenResearch = useCallback(async () => {
    try {
      const view = (await getResearch(sessionId)) ?? researchView;
      if (!view) return;
      setResearchView(view);
      setResearchOpen(true);
    } catch (err) {
      setError(String(err));
    }
  }, [sessionId, researchView, setError]);

  /**
   * Answer the pending approval. The backend matches the request id to its one
   * blocked tool call and ignores a stale id, so a late answer cannot approve
   * anything else. `auth` carries the sudo credentials, when the ask needs
   * them.
   */
  const respondToConfirm = useCallback(
    (confirmed: boolean, auth?: { username: string; password: string }) => {
      const request = pendingConfirm;
      setPendingConfirms((current) => putGate(current, sessionId, null));
      if (request) {
        confirmCommand(request.request_id, confirmed, auth).catch(console.error);
      }
    },
    [pendingConfirm, sessionId]
  );

  /**
   * Submit the pending `todos ask` form: reply to the backend (its tool call
   * is blocked inside the `todos` action) and close the panel. The backend
   * ignores a stale request id, so a late panel cannot answer a newer form.
   */
  const submitTodoAsk = useCallback((answers: TodoAskAnswer[]) => {
    const request = pendingAsk;
    setPendingAsks((current) => putGate(current, sessionId, null));
    if (request) {
      todoAskReply(request.request_id, answers).catch(console.error);
    }
  }, [pendingAsk, sessionId]);

  /** Dismiss the pending form without answering — the tool reports it. */
  const dismissTodoAsk = useCallback(() => {
    const request = pendingAsk;
    setPendingAsks((current) => putGate(current, sessionId, null));
    if (request) {
      todoAskReply(request.request_id, null).catch(console.error);
    }
  }, [pendingAsk, sessionId]);

  // Startup timing anchor: React has mounted and committed. The deltas from
  // `main.tsx`'s `boot:main-entry` mark are the JS parse/execute + mount
  // cost; the config mark that follows is the first IPC round trip. StrictMode
  // re-runs this in dev — `performance.getEntriesByName` keeps the first.
  useEffect(() => {
    performance.mark("boot:app-mount");
  }, []);

  // Warm the transcript chunk once the window is idle (see `warmTranscriptChunk`).
  useEffect(() => warmTranscriptChunk(), []);

  useEffect(() => {
    applyConfigToUi()
      .then((cfg) => {
        themeRef.current = cfg.theme ?? "auto";
        paletteRef.current = cfg.palette ?? "default";
        notifyWhenHiddenRef.current = cfg.notify_when_hidden ?? true;
        applyTheme(cfg.theme, cfg.palette);
        applyGlassEffect(cfg.glass_effect);
        // Voice → typing rhythm. Read before the first turn of the session, so
        // a reply never arrives at provider speed just because the config was
        // still loading.
        configurePacing(cfg.voice?.enabled ?? true);
        setVoiceLayer({
          enabled: cfg.voice?.enabled ?? true,
          proactive: cfg.voice?.proactive ?? true,
        });
      })
      .catch(console.error)
      // The boot veil waits for exactly this: theme, palette and glass level
      // applied means the shell can be shown in its real colours instead of
      // flashing the defaults. A failed read settles it too — a broken config
      // must not leave the window behind a veil.
      .finally(() => veil.markShellReady());
    // The skill selection is workspace-scoped, so it is loaded from the
    // workspace status file instead of the config.
    loadSkillStatus().catch(console.error);
  }, [applyConfigToUi, loadSkillStatus]);

  useEffect(() => {
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    const handler = () => { if (themeRef.current === "auto") applyTheme("auto", paletteRef.current); };
    mq.addEventListener("change", handler);
    return () => mq.removeEventListener("change", handler);
  }, []);

  useEffect(() => {
    listMcpServers()
      .then((servers) => setActiveMcpCount(servers.filter((s) => s.enabled).length))
      .catch(console.error);
  }, []);

  useEffect(() => {
    listSubAgents()
      .then((agents) => {
        setActiveAgentCount(agents.filter((a) => a.enabled).length);
        setAgentEmojis(agentEmojiByName(agents));
      })
      .catch(console.error);
    getAgentOrchestration()
      .then((orch) => {
        setUseAgentsEnabled(orch.use_agents);
        setAutoPlanEnabled(orch.auto_plan);
      })
      .catch(console.error);
  }, []);

  // The archive carries `chat.db` as well, and the import swaps it in place, so
  // the session that is open belongs to the database that was just replaced —
  // continuing in it would write turns under a session id the restored history
  // has never seen. Starting a fresh session and re-reading the sidebar is the
  // same thing a workspace switch does, for the same reason.
  useEffect(() => {
    const unlisten = listen("backup-restored", async () => {
      try {
        resetConversation();
        setHistoryRefreshKey((key) => key + 1);
        // A restored backup can reference skills that are absent from the
        // current workspace, so re-validate before activating them. The `/`
        // picker's cached catalog is dropped too: a backup swap can change the
        // skills or enable/disable sub-agents.
        const [, servers] = await Promise.all([
          applyConfigToUi(),
          listMcpServers(),
        ]);
        setActiveMcpCount(servers.filter((s) => s.enabled).length);
        invalidateCapabilityCatalog();
      } catch (err) {
        console.error(err);
      }
    });
    return () => {
      unlisten.then((fn) => fn());
    };
  }, [applyConfigToUi, resetConversation, invalidateCapabilityCatalog]);

  // `history-changed` is reported by whoever stores a row: this webview (which
  // already has the message in `messages`) and, through the IPC bridge, a
  // plugin's `chat.append` / `chat.new` — a writer this window knows nothing
  // about. The sidebar therefore re-reads its DB on every report, and an open
  // conversation that is *not* the one in flight is re-read as well: a running
  // turn owns its transcript (its rows are only the durable copy of what it
  // already streams), so it is left alone.
  useEffect(() => {
    const unlisten = listen<{ session_id?: string }>("history-changed", async (event) => {
      setHistoryRefreshKey((key) => key + 1);
      const sid = event.payload?.session_id;
      if (!sid || sid !== sessionIdRef.current) return;
      if (streamingRef.current) return;
      const driver = driversRef.current.get(sid);
      if (driver && !driver.isSettled()) return;
      // Only the newest page: this re-read exists for rows this window did not
      // write (a plugin, another window, a turn the backend settled), and those
      // land at the end of the conversation. Reading the whole transcript here
      // was a full pass over the database after every turn.
      const page = await loadSessionMessagePage(sid).catch(() => null);
      // The read is async: the user may have switched sessions meanwhile, and
      // the transcript it would replace is no longer the visible one.
      if (!page || sessionIdRef.current !== sid) return;
      // Merged by row id, so the reader's window survives: a row the page
      // carries again replaces its copy (the turn's own save upserts the
      // provisional terminal row), a new row is appended, and a live row
      // without an id stays at the end.
      setMessages((current) => mergeTranscriptTail(current, recordsToMessages(page.messages)));
      // A window that was empty before the merge knows nothing about what is
      // above it; anything else keeps its own answer.
      if (windowCountRef.current === 0) setHasEarlier(page.has_more);
    });
    return () => {
      unlisten.then((fn) => fn());
    };
  }, []);

  // The macOS menu bar rabbit's right-click menu (New Chat): the backend
  // already brought the window forward; run the same path as the New chat
  // button (a running foreground turn is handed off to its driver, then the
  // view resets).
  useEffect(() => {
    const unlisten = listen("tray-new-chat", () => {
      void newChatRef.current();
    });
    return () => {
      unlisten.then((fn) => fn());
    };
  }, []);

  // The menu bar menu's Settings… row: the backend has already brought the
  // window forward; open the panel it named — the same set a plugin's
  // `ui.open_panel` verb may open.
  useEffect(() => {
    const unlisten = listen<{ panel: string }>("tray-open-panel", (e) => {
      if (isSidebarPanel(e.payload.panel)) setSidebar(e.payload.panel);
    });
    return () => {
      unlisten.then((fn) => fn());
    };
  }, []);

  // The notification card's Retry button: the backend has already brought the
  // window back; run the same retry the failed message's own button runs — for
  // the conversation the card named, as long as it is still the one on screen.
  useEffect(() => {
    const unlisten = listen<{ session_id?: string | null; action?: string }>(
      "notify-turn-action",
      (e) => {
        const sid = e.payload.session_id ?? null;
        if (sid && sid !== sessionIdRef.current) return;
        if (e.payload.action === "retry") retryFailedTurnRef.current();
      },
    );
    return () => {
      unlisten.then((fn) => fn());
    };
  }, []);

  useEffect(() => {
    const unlisteners: Promise<() => void>[] = [];
    unlisteners.push(
      listen("backup-export-start", () => {
        setBackupExporting(true);
        setBackupExportPhase("preparing");
      }),
      listen<string>("backup-export-status", (e) => {
        setBackupExportPhase("status");
        setBackupExportStatus(e.payload);
      }),
      listen("backup-export-done", () => {
        setBackupExporting(false);
        setBackupExportPhase("idle");
        setBackupExportStatus("");
      }),
      listen<string>("backup-export-error", (e) => {
        setBackupExporting(false);
        setBackupExportPhase("idle");
        setBackupExportStatus("");
        setError(t("app.backupExportFailed", { error: e.payload }));
      })
    );

    return () => {
      unlisteners.forEach((p) => p.then((fn) => fn()));
    };
  }, [t]);

  // The Skills panel lists what is on disk; reloading the status when it opens
  // keeps the two in sync (e.g. after a skill was created by self-evolution).
  useEffect(() => {
    if (sidebar === "skills") {
      loadSkillStatus().catch(console.error);
    }
  }, [sidebar, loadSkillStatus]);

  // Persist skill enablement to the workspace status file. Waiting for the
  // initial load avoids writing an empty selection over the stored one.
  useEffect(() => {
    if (!skillStatusLoaded || !skillStatus) return;

    saveSkillsStatus(skillStatus).catch(console.error);
  }, [skillStatus, skillStatusLoaded]);

  // Agent task progress tracking
  useEffect(() => {
    const unlisteners: Promise<() => void>[] = [];
    // Appearance-order numbering for sub-agent rows (`#1`, `#2`, …), so the
    // tool group matches the planner's task ids without exposing long uuids.
    const nextAgentIndex = () =>
      currentToolCallsRef.current.reduce(
        (max, entry) => Math.max(max, entry.agent_index ?? 0),
        0
      ) + 1;
    unlisteners.push(
      // Turn-guard notices from the backend (`turn_guard`): a tool disabled for
      // the rest of the session after repeated failures, or the turn's round /
      // tool-call budget being spent. Both are informational — the turn keeps
      // running — so they surface as a warning notice, never as a failed turn.
      listen<{
        kind: "tool_disabled" | "budget_exhausted" | "stop_summary";
        session_id?: string | null;
        tool?: string;
        failures?: number;
        limit?: number;
        rounds?: number;
        tool_calls?: number;
      }>("chat-notice", (e) => {
        const payload = e.payload;
        if (!payload) return;
        // Route by session: a winding-down turn's notice belongs to the chat
        // that spent the budget, not the one now on screen.
        if (payload.session_id && payload.session_id !== sessionIdRef.current) return;
        if (payload.kind === "stop_summary") {
          // The turn is ending because the user asked it to (Stop → "summarize,
          // then stop"). Informational: the reply that follows IS the summary,
          // so nothing here is a failure or a limit.
          setError(t("app.stopSummaryNotice"), "info");
          return;
        }
        if (payload.kind === "tool_disabled") {
          setError(
            t("app.toolDisabledNotice", {
              tool: payload.tool ?? "",
              limit: payload.limit ?? 0,
            }),
            "warning",
          );
          return;
        }
        setError(
          t("app.budgetExhaustedNotice", {
            rounds: payload.rounds ?? 0,
            toolCalls: payload.tool_calls ?? 0,
          }),
          "warning",
        );
      }),
      listen<AgentTaskEvent>("agent-task-start", (e) => {
        const { agent_id, agent_name, description, task_id, cwd } = e.payload;
        if (e.payload.session_id && e.payload.session_id !== sessionIdRef.current) return;
        if (e.payload.session_id && driversRef.current.has(e.payload.session_id)) return;
        setAgentStatuses((prev) => ({
          ...prev,
          [agent_id]: { status: "running", description },
        }));
        // The panel opens with the task's brief; its conversation fills in as
        // the stream arrives.
        registerAgentTranscript({
          task_id,
          agent_id,
          agent_name,
          prompt: description ?? "",
          session_id: e.payload.session_id ?? null,
        });
        const entry: ToolCallEntry = {
          task_id,
          agent_name,
          kind: "agent",
          agent_index: nextAgentIndex(),
          description: description ?? "",
          status: "running",
          cwd: cwd ?? undefined,
          started_at: Date.now(),
          bus_id: currentMbusIdRef.current ?? undefined,
        };
        currentToolCallsRef.current = [...currentToolCallsRef.current, entry];
        updateActiveAssistantToolCalls(currentToolCallsRef.current);
      }),
      listen<AgentTaskEvent>("agent-task-done", (e) => {
        const { agent_id, summary, task_id, status } = e.payload;
        if (e.payload.session_id && e.payload.session_id !== sessionIdRef.current) return;
        if (e.payload.session_id && driversRef.current.has(e.payload.session_id)) return;
        // Flush the last buffered chunks first: the final tokens of a task must
        // not be dropped when the row settles.
        flushAgentTokenBuffers();
        settleAgentTranscript(task_id, status === "error" ? "error" : "done");
        setAgentStatuses((prev) => ({
          ...prev,
          [agent_id]: { status: "done", summary: summary ?? "" },
        }));
        currentToolCallsRef.current = currentToolCallsRef.current.map((entry) =>
          entry.task_id === task_id
            ? {
                ...entry,
                // `stopped` is neutral, never a green success checkmark.
                status:
                  status === "stopped"
                    ? ("skipped" as const)
                    : status === "error"
                      ? ("error" as const)
                      : ("done" as const),
                summary: summary ?? entry.summary,
                thinking: undefined,
                elapsed_ms: entry.started_at
                  ? Math.max(0, Date.now() - entry.started_at)
                  : undefined,
              }
            : entry
        );
        updateActiveAssistantToolCalls(currentToolCallsRef.current);
      }),
      listen<AgentTaskEvent>("agent-task-error", (e) => {
        const { agent_id, error, task_id } = e.payload;
        if (e.payload.session_id && e.payload.session_id !== sessionIdRef.current) return;
        if (e.payload.session_id && driversRef.current.has(e.payload.session_id)) return;
        settleAgentTranscript(task_id, "error");
        setAgentStatuses((prev) => ({
          ...prev,
          [agent_id]: { status: "error", error: error ?? "" },
        }));
        currentToolCallsRef.current = currentToolCallsRef.current.map((entry) =>
          entry.task_id === task_id
            ? {
                ...entry,
                status: "error" as const,
                error: error ?? undefined,
                thinking: undefined,
                elapsed_ms: entry.started_at
                  ? Math.max(0, Date.now() - entry.started_at)
                  : undefined,
              }
            : entry
        );
        updateActiveAssistantToolCalls(currentToolCallsRef.current);
      }),
      // A planned task that never ran (unknown agent, unmet dependency, user
      // stop). No `agent-task-start` was emitted for it, so the row is created
      // here; otherwise the report would silently be shorter than the plan.
      listen<AgentTaskEvent>("agent-task-skipped", (e) => {
        const { agent_id, agent_name, task_id, reason } = e.payload;
        if (e.payload.session_id && e.payload.session_id !== sessionIdRef.current) return;
        if (e.payload.session_id && driversRef.current.has(e.payload.session_id)) return;
        const text = reason ?? "";
        setAgentStatuses((prev) => ({
          ...prev,
          [agent_id]: { status: "idle" },
        }));
        const exists = currentToolCallsRef.current.some(
          (entry) => entry.task_id === task_id
        );
        currentToolCallsRef.current = exists
          ? currentToolCallsRef.current.map((entry) =>
              entry.task_id === task_id
                ? { ...entry, status: "skipped" as const, description: entry.description || text }
                : entry
            )
          : [
              ...currentToolCallsRef.current,
              {
                task_id,
                agent_name,
                kind: "agent" as const,
                agent_index: nextAgentIndex(),
                description: text,
                status: "skipped" as const,
              },
            ];
        updateActiveAssistantToolCalls(currentToolCallsRef.current);
      }),
      // Selector chip: which agents were chosen for this turn (soft narrowing,
      // the main agent can still call any enabled agent).
      listen<AgentSelectionEvent>("agent-selection", (e) => {
        const { delegate, agents } = e.payload;
        if (e.payload.session_id && e.payload.session_id !== sessionIdRef.current) return;
        if (e.payload.session_id && driversRef.current.has(e.payload.session_id)) return;
        if (!delegate || !agents?.length) return;
        const entry: ToolCallEntry = {
          task_id: `selection-${Date.now()}`,
          agent_name: t("app.agents.selector"),
          kind: "planner",
          description: t("app.agents.selectionDone", {
            count: agents.length,
            names: agents.map((agent) => agent.name).join(", "),
          }),
          status: "done",
        };
        currentToolCallsRef.current = [...currentToolCallsRef.current, entry];
        updateActiveAssistantToolCalls(currentToolCallsRef.current);
      }),
      listen<{
        task_count: number;
        session_id?: string | null;
        mbus?: boolean;
        bus_id?: string | null;
      }>(
        "agent-plan-start",
        (e) => {
          if (e.payload.session_id && e.payload.session_id !== sessionIdRef.current) return;
        if (e.payload.session_id && driversRef.current.has(e.payload.session_id)) return;
          if (e.payload.task_count <= 0) return;
          const mbus = e.payload.mbus === true;
          currentMbusIdRef.current = mbus ? (e.payload.bus_id ?? null) : null;
          const entry: ToolCallEntry = {
            task_id: "planner",
            agent_name: t("app.agents.planner"),
            kind: "planner",
            description: mbus
              ? t("app.agents.plannerMonitoring", { count: e.payload.task_count })
              : t("app.agents.planDone", { count: e.payload.task_count }),
            status: mbus ? "running" : "done",
            started_at: Date.now(),
          };
          const exists = currentToolCallsRef.current.some(
            (item) => item.task_id === "planner"
          );
          currentToolCallsRef.current = exists
            ? currentToolCallsRef.current.map((item) =>
                item.task_id === "planner"
                  ? { ...item, ...entry, mbus: item.mbus }
                  : item
              )
            : [...currentToolCallsRef.current, entry];
          updateActiveAssistantToolCalls(currentToolCallsRef.current);
        }
      ),
      // Planner supervisor: same row as the plan step, now with live activity.
      listen<AgentPlannerStateEvent>("agent-planner-state", (e) => {
        const payload = e.payload;
        if (payload.session_id && payload.session_id !== sessionIdRef.current) return;
        if (!currentMbusIdRef.current || payload.bus_id !== currentMbusIdRef.current) return;
        const status: ToolCallEntry["status"] =
          payload.status === "error"
            ? "error"
            : payload.status === "stopped"
              ? "skipped"
              : payload.status === "done"
                ? "done"
                : "running";
        const entry: ToolCallEntry = {
          task_id: "planner",
          agent_name: t("app.agents.planner"),
          description:
            payload.activity ||
            t("app.agents.plannerMonitoring", { count: payload.task_count }),
          status,
        };
        const exists = currentToolCallsRef.current.some(
          (item) => item.task_id === "planner"
        );
        currentToolCallsRef.current = exists
          ? currentToolCallsRef.current.map((item) =>
              item.task_id === "planner"
                ? { ...item, ...entry, mbus: item.mbus }
                : item
            )
          : [...currentToolCallsRef.current, entry];
        updateActiveAssistantToolCalls(currentToolCallsRef.current);
      }),
      // Planner actions (schedule, mbus send/status/history, subscribe, finish)
      // become their own rows in the tool group. `action_id` is stable across
      // the running → done/error pair, so the row settles in place.
      listen<AgentPlannerActionEvent>("agent-planner-action", (e) => {
        const payload = e.payload;
        if (payload.session_id && payload.session_id !== sessionIdRef.current) return;
        if (!currentMbusIdRef.current || payload.bus_id !== currentMbusIdRef.current) return;
        const description = (() => {
          switch (payload.action) {
            case "schedule":
              return t("app.agents.plannerActionSchedule");
            case "send":
              return t("app.agents.plannerActionSend", { target: payload.target });
            case "status":
              return t("app.agents.plannerActionStatus");
            case "history":
              return t("app.agents.plannerActionHistory");
            case "subscribe":
              return t("app.agents.plannerActionSubscribe", { target: payload.target });
            case "unsubscribe":
              return t("app.agents.plannerActionUnsubscribe", { target: payload.target });
            case "direct":
              return t("app.agents.plannerActionDirect", { target: payload.target });
            case "end_task":
              return t("app.agents.plannerActionEndTask", { target: payload.target });
            case "finish":
              return t("app.agents.plannerActionFinish");
            default:
              return t("app.agents.plannerActionUnknown", { action: payload.action });
          }
        })();
        const entry: ToolCallEntry = {
          task_id: payload.action_id,
          agent_name: t("app.agents.planner"),
          kind: "planner",
          description,
          status: payload.status,
          summary: payload.status === "error" ? undefined : payload.detail || undefined,
          error: payload.status === "error" ? payload.detail || undefined : undefined,
        };
        const exists = currentToolCallsRef.current.some(
          (item) => item.task_id === payload.action_id
        );
        currentToolCallsRef.current = exists
          ? currentToolCallsRef.current.map((item) =>
              item.task_id === payload.action_id ? { ...item, ...entry } : item
            )
          : [...currentToolCallsRef.current, entry];
        updateActiveAssistantToolCalls(currentToolCallsRef.current);
      }),
      // Mission-bus traffic: mirror counts and the last message on the sender
      // and recipient task rows. The full log lives in the Mission panel.
      listen<AgentMbusMessageEvent>("agent-mbus-message", (e) => {
        const payload = e.payload;
        if (payload.session_id && payload.session_id !== sessionIdRef.current) return;
        if (!currentMbusIdRef.current || payload.bus_id !== currentMbusIdRef.current) return;
        const body =
          payload.body.length > 120 ? `${payload.body.slice(0, 120)}…` : payload.body;
        const fromLabel =
          payload.from_id === "planner" ? t("app.agents.planner") : payload.from_name;
        const targetLabel =
          payload.target_kind === "topic"
            ? `#${payload.target_id}`
            : payload.target_id === "planner"
              ? t("app.agents.planner")
              : payload.recipients.map((recipient) => recipient.name).join(", ") ||
                payload.target_id;
        const recipientIds = new Set(payload.recipients.map((recipient) => recipient.id));
        currentToolCallsRef.current = currentToolCallsRef.current.map((entry) => {
          if (entry.task_id === payload.from_id) {
            return {
              ...entry,
              mbus: {
                sent: (entry.mbus?.sent ?? 0) + 1,
                received: entry.mbus?.received ?? 0,
                last: {
                  direction: "out" as const,
                  label: targetLabel,
                  body,
                  kind: payload.target_kind,
                },
              },
            };
          }
          if (recipientIds.has(entry.task_id)) {
            return {
              ...entry,
              mbus: {
                sent: entry.mbus?.sent ?? 0,
                received: (entry.mbus?.received ?? 0) + 1,
                last: {
                  direction: "in" as const,
                  label: fromLabel,
                  body,
                  kind: payload.target_kind,
                },
              },
            };
          }
          return entry;
        });
        updateActiveAssistantToolCalls(currentToolCallsRef.current);
      }),
      listen<{ task_count: number; session_id?: string | null }>("agent-aggregate-done", (e) => {
        // The backend emits this *after* the mission report is assembled, so
        // the step is complete the moment it arrives — rendering it as
        // "running" would spin until the whole final answer is streamed.
        if (e.payload.session_id && e.payload.session_id !== sessionIdRef.current) return;
        if (e.payload.session_id && driversRef.current.has(e.payload.session_id)) return;
        currentToolCallsRef.current = currentToolCallsRef.current.map((entry) =>
          entry.task_id === "planner" && entry.status === "running"
            ? { ...entry, status: "done" as const }
            : entry
        );
        const entry: ToolCallEntry = {
          task_id: `aggregate-${Date.now()}`,
          agent_name: t("app.agents.aggregator"),
          kind: "tool",
          description: t("app.agents.aggregated", { count: e.payload?.task_count ?? 0 }),
          status: "done",
        };
        currentToolCallsRef.current = [...currentToolCallsRef.current, entry];
        updateActiveAssistantToolCalls(currentToolCallsRef.current);
      }),
      listen<{
        session_id?: string | null;
        /** `tool_call.id` of the call this line belongs to. */
        call_id?: string | null;
        /**
         * `queued` opens the call's row, `start` marks its segment running,
         * `progress` updates it, `done` settles it.
         */
        phase?: "queued" | "start" | "progress" | "done";
        /** Only on `done`: false marks the row as failed (or blocked). */
        ok?: boolean;
        /** Only on `done`: what the call produced (see `tools/outcome.rs`). */
        outcome?: ToolCallOutcome | null;
        /** The tool this line belongs to (`run_shell`, `file_actions`, …). */
        tool?: string | null;
        /** `file_actions`' action (`read`, `patch`, …) — picks the kind glyph. */
        action?: string | null;
        /** The guard or the turn's budget refused the call: not run, not failed. */
        blocked?: boolean | null;
        /** Why it was refused: `disabled` or `budget`. */
        blocked_reason?: string | null;
        text: string;
      }>("tool-call", (e) => {
        // Route by session: a winding-down turn's tool step must not settle
        // rows or appear inside the chat the user already switched to. No
        // session context (null) passes — those callers have no leak surface.
        if (e.payload.session_id && e.payload.session_id !== sessionIdRef.current) return;
        if (e.payload.session_id && driversRef.current.has(e.payload.session_id)) return;
        const text = e.payload.text ?? "";
        // Parse label from *italics* and optional code block detail
        const firstLine = text.split('\n')[0];
        // Capture emoji before asterisks and the label inside asterisks
        const labelMatch = firstLine.match(/^(.*?)\*(.+?)\*$/);
        let label: string;
        if (labelMatch) {
          const emoji = labelMatch[1].trim();
          const text = labelMatch[2];
          label = emoji ? `${emoji} ${text}` : text;
        } else {
          label = firstLine.replace(/[*]/g, '').trim();
        }
        const codeMatch = text.match(/```(?:\w+)?\n([\s\S]+?)\n```/);
        const detail = codeMatch ? codeMatch[1].trim() : undefined;

        const callId = e.payload.call_id ?? undefined;
        const tool = e.payload.tool ?? undefined;
        const action = e.payload.action ?? undefined;
        if (callId) {
          // A call-scoped event belongs to exactly one row. With a parallel
          // round several rows are open at once, so "settle every running
          // row" is wrong here — that is the whole reason the backend sends
          // `call_id`: the row is created by the first event of the call and
          // closed by its `done`.
          const phase = e.payload.phase;
          const existing = currentToolCallsRef.current.some((tc) => tc.task_id === callId);
          if (phase === "done") {
            // A refused call is not a failure: it never ran, so it must not
            // land in the failure count or wear the red dot. The backend sends
            // a reason code, the sentence is written here.
            const blockedReason = e.payload.blocked
              ? e.payload.blocked_reason === "budget"
                ? ("budget" as const)
                : ("disabled" as const)
              : undefined;
            const status: ToolCallStatus = blockedReason
              ? "blocked"
              : e.payload.ok === false
                ? "error"
                : "done";
            const blockedNote = blockedReason
              ? t(`toolGroup.blocked.${blockedReason}`)
              : undefined;
            // The backend measured the result when it settled; without it a
            // failed call was only ever a red dot, because the tool's output
            // never reaches this side of the bridge.
            const outcome = e.payload.outcome ?? undefined;
            const failure = outcome?.error;
            currentToolCallsRef.current = existing
              ? currentToolCallsRef.current.map((tc) =>
                  tc.task_id === callId
                    ? {
                        ...tc,
                        status,
                        tool: tool ?? tc.tool,
                        action: action ?? tc.action,
                        blocked_reason: blockedReason ?? tc.blocked_reason,
                        outcome: outcome ?? tc.outcome,
                        error: failure ?? tc.error,
                        summary: blockedNote ?? tc.summary ?? detail,
                      }
                    : tc
                )
              : [
                  ...currentToolCallsRef.current,
                  {
                    task_id: callId,
                    agent_name: t("app.agents.tool"),
                    kind: "tool" as const,
                    description: label,
                    status,
                    summary: blockedNote ?? detail,
                    outcome,
                    error: failure,
                    tool,
                    action,
                    blocked_reason: blockedReason,
                  },
                ];
          } else if (phase === "queued") {
            // The row exists from the moment the round is planned — as
            // `queued`, because a barrier call waits behind its concurrent
            // siblings and claiming it "runs" would be a lie the reader can
            // see. No clock yet: `start` starts it.
            currentToolCallsRef.current = existing
              ? currentToolCallsRef.current.map((tc) =>
                  tc.task_id === callId
                    ? {
                        ...tc,
                        description: label || tc.description,
                        tool: tool ?? tc.tool,
                        action: action ?? tc.action,
                      }
                    : tc
                )
              : [
                  ...currentToolCallsRef.current,
                  {
                    task_id: callId,
                    agent_name: t("app.agents.tool"),
                    kind: "tool" as const,
                    description: label,
                    status: "queued" as const,
                    summary: detail,
                    tool,
                    action,
                  },
                ];
          } else if (phase === "start") {
            // Its segment is running (or an approval released it): this is what
            // turns the row green, and the clock starts here so the elapsed
            // figure is the time the tool took, not the time it waited.
            currentToolCallsRef.current = existing
              ? currentToolCallsRef.current.map((tc) =>
                  tc.task_id === callId
                    ? {
                        ...tc,
                        status: "running" as const,
                        description: label || tc.description,
                        tool: tool ?? tc.tool,
                        action: action ?? tc.action,
                        started_at: tc.started_at ?? Date.now(),
                      }
                    : tc
                )
              : [
                  ...currentToolCallsRef.current,
                  {
                    task_id: callId,
                    agent_name: t("app.agents.tool"),
                    kind: "tool" as const,
                    description: label,
                    status: "running" as const,
                    summary: detail,
                    started_at: Date.now(),
                    tool,
                    action,
                  },
                ];
          } else {
            // `progress` — the tool's own line of output.
            currentToolCallsRef.current = existing
              ? currentToolCallsRef.current.map((tc) =>
                  tc.task_id === callId
                    ? {
                        ...tc,
                        description: label || tc.description,
                        summary: detail ?? tc.summary,
                        tool: tool ?? tc.tool,
                        action: action ?? tc.action,
                        // A tool that reports its own output is running: this
                        // covers a `start` that raced the line.
                        status: tc.status === "queued" ? ("running" as const) : tc.status,
                        started_at: tc.started_at ?? Date.now(),
                      }
                    : tc
                )
              : [
                  ...currentToolCallsRef.current,
                  {
                    task_id: callId,
                    agent_name: t("app.agents.tool"),
                    kind: "tool" as const,
                    description: label,
                    status: "running" as const,
                    summary: detail,
                    started_at: Date.now(),
                    tool,
                    action,
                  },
                ];
          }
          updateActiveAssistantToolCalls(currentToolCallsRef.current);
          hasRunningToolCallRef.current = currentToolCallsRef.current.some(
            (tc) => isActiveStatus(tc.status) && tc.kind !== "agent" && tc.kind !== "planner"
          );
          return;
        }

        const entry: ToolCallEntry = {
          task_id: crypto.randomUUID(),
          agent_name: t("app.agents.tool"),
          kind: "tool",
          description: label,
          status: "running",
          summary: detail,
        };

        currentToolCallsRef.current = [
          ...currentToolCallsRef.current.map((tc) =>
            // Only the main chat's own steps settle here. A sub-agent row and
            // the planner have their own terminal events; settling them on the
            // next main tool call is what showed a green checkmark while a task
            // was still running. Call-scoped events never reach this path, so a
            // parallel round cannot close a sibling's row.
            isActiveStatus(tc.status) && tc.kind !== "agent" && tc.kind !== "planner"
              ? { ...tc, status: "done" as const }
              : tc
          ),
          entry,
        ];
        updateActiveAssistantToolCalls(currentToolCallsRef.current);
        hasRunningToolCallRef.current = true;
      }),
      listen<AgentTaskTokenEvent>("agent-task-token", (e) => {
        // Sub-agent output (llm / cli / cloud) arrives token by token; buffer
        // it and let the flush interval update the entry, so a long stream does
        // not re-render the whole transcript per token. The first chunk of a
        // task is applied immediately: it is the row's first visible text.
        const { task_id, token } = e.payload;
        if (e.payload.session_id && e.payload.session_id !== sessionIdRef.current) return;
        if (e.payload.session_id && driversRef.current.has(e.payload.session_id)) return;
        if (!task_id || !token) return;
        appendAgentBuffer(task_id, { text: token });
        bufferAgentTranscript(task_id, { text: token });
      }),
      listen<AgentTaskReasoningEvent>("agent-task-reasoning", (e) => {
        // Reasoning is streamed separately from content: it is usually the
        // very first thing the model produces, so it makes a blank row show
        // "thinking" within a second instead of waiting for the answer.
        const { task_id, token } = e.payload;
        if (e.payload.session_id && e.payload.session_id !== sessionIdRef.current) return;
        if (e.payload.session_id && driversRef.current.has(e.payload.session_id)) return;
        if (!task_id || !token) return;
        appendAgentBuffer(task_id, { reasoning: token.length });
        bufferAgentTranscript(task_id, { reasoning: token });
      }),
      listen<AgentTaskToolEvent>("agent-task-tool", (e) => {
        // A tool call inside a sub-agent task. It updates only the activity
        // line — never the row status (the task's own `agent-task-done` /
        // `agent-task-error` owns that).
        const { task_id, phase, tool, detail, text, duration_ms } = e.payload;
        if (e.payload.session_id && e.payload.session_id !== sessionIdRef.current) return;
        if (e.payload.session_id && driversRef.current.has(e.payload.session_id)) return;
        if (!task_id) return;
        if (phase === "start") {
          const label = [tool, detail].filter(Boolean).join(" · ").trim();
          appendAgentTranscriptTool(task_id, label);
        }
        currentToolCallsRef.current = currentToolCallsRef.current.map((entry) => {
          if (entry.task_id !== task_id || entry.kind !== "agent") return entry;
          if (phase === "progress") {
            return text
              ? { ...entry, activity: text.trim().slice(0, 200), thinking: undefined }
              : entry;
          }
          if (phase === "start") {
            const label = [tool, detail].filter(Boolean).join(" · ").trim();
            return label
              ? { ...entry, activity: label.slice(0, 200), thinking: undefined }
              : entry;
          }
          // done: keep the tool name visible; the duration is informational.
          const seconds =
            duration_ms !== undefined ? ` · ${(duration_ms / 1000).toFixed(1)}s` : "";
          const label = [tool, detail].filter(Boolean).join(" · ");
          return {
            ...entry,
            activity: (label + seconds).trim().slice(0, 200),
          };
        });
        updateActiveAssistantToolCalls(currentToolCallsRef.current);
      }),
      listen<{ session_id?: string | null; skill_name: string; call_id?: string | null }>(
        "skill-loaded",
        (e) => {
          // Structured skill-load event. The entry carries `skill_name`, which
          // is what later turns send back as `loaded_skills`. Session-routed: a
          // winding-down turn must not record its skill in another chat.
          if (e.payload.session_id && e.payload.session_id !== sessionIdRef.current) return;
        if (e.payload.session_id && driversRef.current.has(e.payload.session_id)) return;
          const skillName = e.payload.skill_name;
          if (!skillName) return;
          const description = t("app.agents.loadingSkill", { name: skillName });
          const callId = e.payload.call_id ?? undefined;
          if (callId) {
            // The `use_skill` call owns this row: `tool-call` events of the
            // same call (`progress`/`done`) apply to it, so nothing else is
            // settled here.
            const existing = currentToolCallsRef.current.some((tc) => tc.task_id === callId);
            currentToolCallsRef.current = existing
              ? currentToolCallsRef.current.map((tc) =>
                  tc.task_id === callId
                    ? { ...tc, description, skill_name: skillName, status: "running" as const }
                    : tc
                )
              : [
                  ...currentToolCallsRef.current,
                  {
                    task_id: callId,
                    agent_name: t("app.agents.tool"),
                    kind: "tool" as const,
                    description,
                    status: "running" as const,
                    skill_name: skillName,
                  },
                ];
            updateActiveAssistantToolCalls(currentToolCallsRef.current);
            hasRunningToolCallRef.current = true;
            return;
          }
          const entry: ToolCallEntry = {
            task_id: crypto.randomUUID(),
            agent_name: t("app.agents.tool"),
            kind: "tool",
            description,
            status: "running",
            skill_name: skillName,
          };
          currentToolCallsRef.current = [
            ...currentToolCallsRef.current.map((tc) =>
              isActiveStatus(tc.status) && tc.kind !== "agent" && tc.kind !== "planner"
                ? settleInFlight(tc, "done")
                : tc
            ),
            entry,
          ];
          updateActiveAssistantToolCalls(currentToolCallsRef.current);
          hasRunningToolCallRef.current = true;
        }
      ),
      listen<{ items: ChatInjection[]; session_id?: string }>("chat-injected", (e) => {
        // The backend drained these into the next request, so the model has
        // seen them. Anything still queued stays a chip until it either lands
        // here or the turn ends (see `onDone`, which re-sends the leftovers).
        //
        // The payload carries the turn's session: a turn that is still winding
        // down (a foreground tool finishing after Stop, a confirmation timing
        // out) must not announce its deliveries inside another chat. Same rule
        // the `background-task-state` / `background-waiting` listeners apply.
        if (e.payload?.session_id && e.payload.session_id !== sessionIdRef.current) return;
        const items = e.payload?.items ?? [];
        if (items.length === 0) return;
        const delivered = new Set(items.map((item) => item.id));
        pendingInjectionsRef.current = pendingInjectionsRef.current.filter(
          (item) => !delivered.has(item.id)
        );
        setPendingInjections(pendingInjectionsRef.current);
        currentInjectionsRef.current = [...currentInjectionsRef.current, ...items];
        const targetId = currentAssistantMessageIdRef.current;
        if (!targetId) return;
        setMessages((prev) =>
          prev.map((m) =>
            m.id === targetId
              ? { ...m, injections: [...(m.injections ?? []), ...items] }
              : m
          )
        );
      }),
      // Background tool task lifecycle. The entry is upserted by the `bg-…`
      // task id, so a task keeps one row from start to finish and the cancel
      // button can target it.
      listen<BackgroundTaskState>("background-task-state", (e) => {
        const task = e.payload;
        if (!task) return;
        // A late event from a previous session must not leak into this one.
        if (task.session_id && task.session_id !== sessionIdRef.current) return;
        setBackgroundTasks((prev) => {
          const next = [...prev];
          const index = next.findIndex((item) => item.id === task.id);
          if (index >= 0) next[index] = task;
          else next.push(task);
          return next;
        });
        // The row's kind glyph comes from the tool the task runs (`run_shell`,
        // or a `file_actions` action routed into the background by
        // `background_task`), and `cancelled` is a state of its own: a task the
        // user stopped is not a task that completed.
        const status: ToolCallEntry["status"] =
          task.status === "running"
            ? "running"
            : task.status === "failed"
              ? "error"
              : task.status === "cancelled"
                ? "cancelled"
                : "done";
        const entry: ToolCallEntry = {
          task_id: task.id,
          agent_name: t("app.background.toolName"),
          kind: "tool",
          tool: task.tool,
          description: task.label,
          status,
          summary: task.preview,
          background: true,
        };
        const exists = currentToolCallsRef.current.some(
          (item) => item.task_id === task.id
        );
        currentToolCallsRef.current = exists
          ? currentToolCallsRef.current.map((item) =>
              item.task_id === task.id ? { ...item, ...entry } : item
            )
          : [...currentToolCallsRef.current, entry];
        updateActiveAssistantToolCalls(currentToolCallsRef.current);
      }),
      listen<{ pending?: number; session_id?: string }>("background-waiting", (e) => {
        if (
          e.payload?.session_id &&
          e.payload.session_id !== sessionIdRef.current
        ) {
          return;
        }
        setBackgroundWaiting(e.payload?.pending ?? 0);
      }),
    );
    return () => {
      unlisteners.forEach((p) => p.then((fn) => fn()));
    };
  }, [
    updateActiveAssistantToolCalls,
    flushAgentTokenBuffers,
    appendAgentBuffer,
    t,
  ]);

  // Flush buffered sub-agent output into its task row a few times per second
  // (see the `agent-task-token` / `agent-task-reasoning` listeners above). The
  // first chunk of a task bypasses this timer (leading edge).
  useEffect(() => {
    const interval = window.setInterval(flushAgentTokenBuffers, 400);
    return () => window.clearInterval(interval);
  }, [flushAgentTokenBuffers]);

  // The timer listener is registered once, so it reads the active session from
  // a ref instead of re-subscribing whenever the user switches chats.
  useEffect(() => {
    sessionIdRef.current = sessionId;
  }, [sessionId]);

  // Background tool tasks are turn-scoped, but a session switch (or a reloaded
  // window) must never show another chat's tasks. The read is cancelled on the
  // next switch: two requests race, and the older one landing last used to
  // paint the conversation the user just left over the one they opened.
  useEffect(() => {
    setBackgroundTasks([]);
    setBackgroundWaiting(0);
    if (!sessionId) return;
    let cancelled = false;
    listBackgroundTasks(sessionId)
      .then((tasks) => {
        if (!cancelled) setBackgroundTasks(tasks);
      })
      .catch((err) => console.error("Failed to load background tasks", err));
    return () => {
      cancelled = true;
    };
  }, [sessionId]);

  // Safety net for the turn boundary. Tasks are turn-scoped, so once the turn
  // is over nothing can still be `running`: the backend tore every runner down
  // and dropped its entry (`end_turn_cleanup`), and its own report is discarded
  // by that teardown. Rows left here are therefore stale by definition — drop
  // them and zero the waiting chip, so a missed or late event can never leave
  // the panel spinning on work that is already gone.
  useEffect(() => {
    // A turn owned by a background driver is not `streaming` in this window,
    // yet it is just as alive: its tasks (and the servers they started) live
    // until the backend tears that turn down, so the net must not clear them.
    const owner = driversRef.current.get(sessionId);
    if (streaming || (owner && !owner.isSettled())) return;
    setBackgroundTasks((prev) =>
      prev.some((task) => task.status === "running")
        ? prev.filter((task) => task.status !== "running")
        : prev
    );
    setBackgroundWaiting(0);
  }, [streaming, sessionId, driversVersion]);

  // ── The plan, and how long this conversation has been quiet ────────────────
  // One read per (session, turn end): the resume strip above the composer and
  // the proactive layer need the same list, and the panel inside the message
  // that created it keeps its own copy.
  useEffect(() => {
    if (!sessionId) {
      setActiveTodo(null);
      return;
    }
    // A turn may still be writing the list, so a read now would be stale.
    if (streaming) return;
    let cancelled = false;
    getActiveTodoList(sessionId)
      .then((list) => {
        if (!cancelled) setActiveTodo(list);
      })
      .catch(() => {
        if (!cancelled) setActiveTodo(null);
      });
    return () => {
      cancelled = true;
    };
  }, [sessionId, streaming]);

  // When this conversation last changed, from the backend: opening an old chat
  // must read as "we left off at 23:41", not as "we are here now".
  useEffect(() => {
    if (!sessionId) {
      setLastActivityMs(null);
      return;
    }
    let cancelled = false;
    listSessionActivity(sessionId)
      .then((rows) => {
        if (cancelled) return;
        const mine = rows.find((row) => row.session_id === sessionId);
        if (mine) setLastActivityMs(mine.updated_at_ms);
      })
      .catch(() => {
        // A failed probe leaves the previous value: the strip then shows the
        // plan without a time, which is still true.
      });
    return () => {
      cancelled = true;
    };
  }, [sessionId]);

  // A turn starting or ending is this conversation's newest activity.
  useEffect(() => {
    setLastActivityMs(Date.now());
  }, [streaming]);

  // Delay timers: initial list, live updates, and the resume hook.
  useEffect(() => {
    listTimers()
      .then(setTimers)
      .catch((err) => console.error("Failed to load timers", err));
    getSleepLockState()
      .then(setSleepLock)
      .catch((err) => console.error("Failed to load sleep-lock state", err));

    const unlisteners: Promise<() => void>[] = [];
    unlisteners.push(
      listen<TimerEntry[]>("timer-state", (e) => setTimers(e.payload ?? [])),
      // The sleep lock is held while a timer is pending or a chat turn is
      // streaming; the badge above the input mirrors it.
      listen<SleepLockState>("sleep-lock", (e) =>
        setSleepLock(e.payload ?? { active: false, holders: 0 }),
      ),
      listen<TimerEntry>("timer-fired", (e) => {
        const timer = e.payload;
        if (!timer) return;
        // A timer always resumes its own session, so the prompt is queued even
        // when another chat is open — the flush effect opens that chat's own
        // turn behind a driver. Returning here after the notice dropped the
        // wake-up the goal loop suspended itself for ("the turn resumes when a
        // timer fires", `llm_complete/engine.rs`): a conversation left in the
        // background stopped for good, and the notice was the only copy of the
        // prompt. The notice stays as the hint that another chat just woke up.
        if (timer.session_id && timer.session_id !== sessionIdRef.current) {
          setTimerNotice(timer);
        }
        // Queue the resume prompt; the effect below sends it once the chat is
        // idle. Queuing (instead of sending directly) means a timer that fires
        // mid-reply still continues the task when the reply finishes. The
        // prompt keeps the timer's session: switching chats must not make it
        // fire there.
        setPendingAutoPrompts((prev) => [
          ...prev,
          { text: timerPromptText(timer), session_id: timer.session_id || sessionIdRef.current },
        ]);
        // The announcement: the timer has resumed its conversation either
        // way, this is the card that says so while the window is in the
        // background (and carries the snooze button).
        notifyTimer(timer, notifyWhenHiddenRef.current);
      }),
    );
    return () => {
      unlisteners.forEach((p) => p.then((fn) => fn()));
    };
  }, []);

  // Remember when the running turn started, so the sleep-lock badge can count
  // it up. `streaming` flips false→true at the start of a turn (send / retry)
  // and back to false only when the turn ends, is stopped, or the chat is
  // switched — one transition is one turn, so a chain of mid-turn requests
  // keeps its original start.
  useEffect(() => {
    if (streaming) {
      setTurnStartedAt((prev) => prev ?? Date.now());
    } else {
      setTurnStartedAt(null);
    }
  }, [streaming]);

  // Tick the countdowns — only while something is actually pending (or a turn
  // is running, which is what the badge's elapsed time follows).
  useEffect(() => {
    if (timers.length === 0 && !streaming) return;
    const id = window.setInterval(() => setTimerTick(Date.now()), 1000);
    return () => window.clearInterval(id);
  }, [timers.length, streaming]);

  const handleCancelTimer = useCallback(async (id: string) => {
    try {
      await cancelTimer(id);
      setTimers((prev) => prev.filter((timer) => timer.id !== id));
    } catch (err) {
      setError(String(err));
    }
  }, []);

  /** Stop one background tool task (its process tree is terminated). */
  const handleCancelBackgroundTask = useCallback(
    async (taskId: string) => {
      try {
        const updated = await cancelBackgroundTask(taskId);
        setBackgroundTasks((prev) => {
          const next = [...prev];
          const index = next.findIndex((task) => task.id === updated.id);
          if (index >= 0) next[index] = updated;
          return next;
        });
        currentToolCallsRef.current = currentToolCallsRef.current.map((entry) =>
          entry.task_id === updated.id
            ? { ...entry, status: "done" as const, summary: updated.preview }
            : entry
        );
        updateActiveAssistantToolCalls(currentToolCallsRef.current);
      } catch (err) {
        setError(String(err));
      }
    },
    [updateActiveAssistantToolCalls]
  );

  /**
   * Push one piece of text into the turn that is currently running.
   *
   * It joins the model at the next request boundary (before the next tool
   * round or the final answer), which is the only place a turn can accept new
   * input — a stream already in flight cannot be appended to. When no turn
   * accepts it (the reply ended in the meantime), the text is queued as a
   * normal next-turn message instead of being dropped.
   */
  const injectText = useCallback(
    async (rawText: string): Promise<boolean> => {
      const text = rawText.trim();
      if (!text || backupExporting) return false;

      const item: ChatInjection = {
        id: crypto.randomUUID(),
        text,
        created_at_ms: Date.now(),
      };
      pendingInjectionsRef.current = [...pendingInjectionsRef.current, item];
      setPendingInjections(pendingInjectionsRef.current);

      try {
        const { accepted } = await injectUserMessage(sessionId, item.id, text);
        if (accepted) return true;
      } catch (err) {
        console.error("Failed to inject mid-turn message", err);
      }

      // The turn had already made its last request: send it as the next turn.
      pendingInjectionsRef.current = pendingInjectionsRef.current.filter(
        (pending) => pending.id !== item.id
      );
      setPendingInjections(pendingInjectionsRef.current);
      setPendingAutoPrompts((prev) => [...prev, { text, session_id: sessionId }]);
      return false;
    },
    [sessionId, backupExporting]
  );

  const appendInjection = useCallback(async () => {
    const text = input.trim();
    if (!text || !streaming || backupExporting) return;
    setInput("");
    await injectText(text);
  }, [input, streaming, backupExporting, injectText]);

  /**
   * Turn-end flush: an injection still queued when the turn ended never
   * reached a request (the model never saw it), so queue its text as the next
   * user turn instead of letting it disappear with the window. The session is
   * the turn's own — the prompt may only fire inside that chat.
   */
  const flushUndeliveredInjections = useCallback((sessionId: string) => {
    const undelivered = pendingInjectionsRef.current;
    if (undelivered.length === 0) return;
    pendingInjectionsRef.current = [];
    setPendingInjections([]);
    setPendingAutoPrompts((prev) => [
      ...prev,
      ...undelivered.map((item) => ({ text: item.text, session_id: sessionId })),
    ]);
  }, []);

  // ── Multi-session: foreground → background turn handoff ──────────────────
  // The user opens a new chat (or switches history) while a reply streams:
  // instead of blocking the switch (the old behaviour), the running turn is
  // published into a background driver that keeps listening to its events and
  // persists the assistant row when the turn settles. Ownership is exclusive:
  // after the handoff the global listeners skip this session and the composer
  // serves the new conversation.
  const handoffForegroundTurn = useCallback(async (): Promise<boolean> => {
    if (!streaming) return false;
    const sessionId = sessionIdRef.current;
    const turnId = currentTurnIdRef.current
      ?? runningSessions[sessionId]?.turn_id
      ?? null;
    if (!turnId) {
      // No turn id (an old relay without turn ids): the old safe behaviour.
      setError(t("app.sessionSwitchBlocked"), "warning");
      return false;
    }

    const assistantId = currentAssistantMessageIdRef.current;
    const assistantRow = messagesDataRef.current.find((m) => m.id === assistantId);
    const seedStats = turnStatsRef.current
      ? { ...turnStatsRef.current }
      : null;
    const seedContent = typeof assistantRow?.content === "string" ? assistantRow.content : "";
    const seedReasoning = assistantRow?.reasoning_content ?? "";

    const driver = new BackgroundTurnDriver(
      driverHost,
      sessionId,
      turnId
    );
    // Subscribe first (unarmed): the listeners ignore everything until `arm`,
    // so no event can be lost or double-processed across the boundary.
    await driver.subscribe();

    // …but that round trip is not atomic with the arm below: the turn can end
    // while it runs, and the foreground listeners (still live until the
    // teardown) settle it. Arming then would hand this session a driver that
    // waits for an end which already happened — Stop cancels nothing and no
    // output ever arrives again. The backend, asked right here, decides.
    const backendTurn = await getTurnSnapshot(sessionId).catch(() => null);
    if (
      !backendTurn ||
      backendTurn.turn_id !== turnId ||
      currentAssistantMessageIdRef.current !== assistantId
    ) {
      driver.dispose();
      return true;
    }

    // Arm + tear down the foreground machinery in one synchronous step.
    driver.arm({
      sessionId,
      turnId,
      assistantId: assistantId ?? "",
      messages: messagesDataRef.current,
      content: seedContent,
      reasoning: seedReasoning,
      toolCalls: currentToolCallsRef.current,
      injections: currentInjectionsRef.current,
      pendingInjections: pendingInjectionsRef.current,
      stats: seedStats,
    });
    if (cleanupRef.current) {
      cleanupRef.current();
      cleanupRef.current = null;
    }
    driversRef.current.set(sessionId, driver);
    driver.onSettled(() => {
      driversRef.current.delete(sessionId);
      setPendingConfirms((current) => putGate(current, sessionId, null));
      setPendingAsks((current) => putGate(current, sessionId, null));
      bumpDrivers();
    });
    // No transcript → bump: the token stream of a turn that now belongs to a
    // driver must not re-render the window the user switched to. Ownership
    // changes are the only thing this state exists for.
    bumpDrivers();

    // Reset the foreground for the next conversation, like `clearChat`.
    currentAssistantMessageIdRef.current = null;
    currentToolCallsRef.current = [];
    pendingAgentTokensRef.current.clear();
    currentMbusIdRef.current = null;
    currentInjectionsRef.current = [];
    hasRunningToolCallRef.current = false;
    currentTurnIdRef.current = null;
    currentUserMsgIdRef.current = null;
    turnStatsRef.current = null;
    pendingInjectionsRef.current = [];
    setPendingInjections([]);
    pendingTurnWriteRef.current = null;
    setAgentStatuses({});
    setStreaming(false);
    return true;
  }, [streaming, runningSessions, driverHost, bumpDrivers]);

  /**
   * Bring a conversation into the main frame from rows already read.
   *
   * The one switch path, shared by the history list and by the notification
   * card's click: a running reply of the *current* conversation is handed to
   * its background driver first, and a conversation whose turn kept running is
   * re-attached before it is shown — loading the persisted rows instead looks
   * like a dead chat with no output and no Stop.
   *
   * Returns `false` only when the visible turn could not be handed over (the
   * user has already been told why); the caller must then leave the frame
   * alone.
   */
  const openSessionInFrame = useCallback(
    async (sid: string, msgs: Message[], hasEarlierRows = false): Promise<boolean> => {
      // Multi-session: switching is always allowed. A running reply of the
      // CURRENT conversation is handed to its background driver first; a
      // session whose turn already runs in a driver shows its live transcript
      // (the driver-visible effect owns `messages`).
      if (streaming) {
        const handed = await handoffForegroundTurn();
        if (!handed) return false;
      }
      // A conversation whose turn kept running (it carries a Running badge)
      // must be re-attached before it is shown: loading the persisted rows
      // instead looks like a dead chat with no output and no Stop.
      // `ensureDriverFor` returns null when the turn is over — then the badge
      // is dropped and the rows below are the truth.
      const existingDriver = driversRef.current.get(sid);
      const driver =
        existingDriver && !existingDriver.isSettled()
          ? existingDriver
          : runningSessions[sid]
            ? await ensureDriverFor(sid)
            : null;
      if (!driver) {
        if (cleanupRef.current) { cleanupRef.current(); cleanupRef.current = null; }
        setStreaming(false);
        // The loaded transcript is another conversation: turn-scoped
        // leftovers (queued injection chips above the input) must not
        // surface over it, and the session guard reads `sessionIdRef`,
        // so sync it in the same step as the id swap.
        pendingInjectionsRef.current = [];
        setPendingInjections([]);
        currentInjectionsRef.current = [];
        showTranscript(msgs, hasEarlierRows);
        // Per-session draft: restore the text this conversation was holding
        // (empty for one never typed into).
        setInput(composerDraftRef.current.get(sid) ?? "");
      }
      // A loaded transcript starts pinned to its newest turn.
      followBottomRef.current = true;
      sessionIdRef.current = sid;
      setSessionId(sid);
      resetEmbeddedAgents();

      const lastMsg = msgs.length > 0 ? msgs[msgs.length - 1] : null;
      // A reply the app itself cut off leaves either nothing (the process died
      // before a word was stored) or a bare interrupted marker. Both mean the
      // user's last message never got its answer, so the retry affordance
      // belongs on that message — retrying discards the marker with the rest of
      // the cut-off attempt.
      const cutOff =
        lastMsg?.role === "assistant" &&
        lastMsg.status === "interrupted" &&
        !(typeof lastMsg.content === "string" ? lastMsg.content.trim() : "");
      const retryTarget = cutOff ? msgs[msgs.length - 2] : lastMsg;
      if (retryTarget?.role === "user") {
        setPendingRetryMessageId(retryTarget.id);
      } else {
        setPendingRetryMessageId(null);
      }
      return true;
    },
    [
      streaming,
      runningSessions,
      handoffForegroundTurn,
      ensureDriverFor,
      resetEmbeddedAgents,
      showTranscript,
    ]
  );

  /**
   * The desktop card was clicked and named a conversation: the backend has
   * already brought the window back, so this side only has to open that
   * conversation — from the stored rows, or by re-attaching the turn still
   * running behind it (it is the one the user left, so the rows alone would
   * show a transcript that is missing everything generated since).
   *
   * A card about the conversation already on screen changes nothing: the
   * window is back, which is all that click asked for.
   */
  const openFromNotifyRef = useRef<(sid: string) => void>(() => {});
  useEffect(() => {
    openFromNotifyRef.current = (sid) => {
      if (!sid || sid === sessionIdRef.current) return;
      void (async () => {
        const rows = await loadSessionMessages(sid).catch(() => null);
        // No rows means the conversation was deleted (or never stored) while
        // the card was up: opening it would show an empty chat under an id the
        // next message would resurrect. The window is back, which will do.
        if (!rows || rows.length === 0) return;
        await openSessionInFrame(sid, recordsToMessages(rows));
      })();
    };
  }, [openSessionInFrame]);

  useEffect(() => {
    const unlisten = onNotifyOpenSession((sid) => openFromNotifyRef.current(sid));
    return () => {
      unlisten.then((fn) => fn());
    };
  }, []);

  // A plugin's `ui.*` verb. Every action is one the window already takes for
  // a user gesture; the host object is rebuilt per event so the handlers read
  // the current state, not the state of the render that registered.
  useEffect(() => {
    const unlisten = onPluginUi((cmd) => {
      const what = runPluginUi(cmd, {
        openSession: (sid) => void openFromNotifyRef.current(sid),
        openPanel: (panel) => setSidebar(panel),
        toast: (text, tone) => setError(text, tone),
      });
      console.info("[plugin-ui]", cmd.plugin, what);
    });
    return () => {
      unlisten.then((fn) => fn());
    };
  }, [setError]);

  /**
   * Adopt the plugin roster's toolbar menus (`PluginView.menus`), gated on the
   * plugin system's master switch. Same refresh cadence as the convertible
   * extensions: mount, focus (throttled), the `plugin-state` event and the
   * `pluginRosterVersion` bump when the manager modal closes, so a plugin
   * installed or toggled there lands without a restart.
   */
  useEffect(() => {
    let cancelled = false;
    const load = async (): Promise<void> => {
      try {
        const [cfg, views] = await Promise.all([getConfig(), listPlugins()]);
        if (cancelled) return;
        setPluginsEnabled(cfg.plugins_enabled ?? false);
        setPluginViews(views);
      } catch (err) {
        console.error("Failed to load plugin menus", err);
      }
    };
    void load();
    let lastRefresh = Date.now();
    const onFocus = (): void => {
      if (Date.now() - lastRefresh < 3000) return;
      lastRefresh = Date.now();
      void load();
    };
    window.addEventListener("focus", onFocus);
    const unlisten = onPluginState(() => {
      void load();
    });
    return () => {
      cancelled = true;
      window.removeEventListener("focus", onFocus);
      unlisten.then((fn) => fn()).catch(() => {});
    };
  }, [pluginRosterVersion]);

  const pluginMenus = useMemo(
    () => visiblePluginMenus(pluginViews, pluginsEnabled),
    [pluginViews, pluginsEnabled],
  );

  /**
   * Close the plugin manager modal and re-read what a session in it can have
   * changed: the convertible extensions (the `@` popup) and the plugin toolbar
   * menus, whose roster bump re-runs their load effect. Before the modal, the
   * manager was its own webview and the window focus that followed its close
   * did this.
   */
  const closePluginManager = useCallback(() => {
    setPluginManager(null);
    void refreshConvertibleExtensions();
    setPluginRosterVersion((version) => version + 1);
  }, []);

  /** Run one plugin menu action through the same open paths a click uses. */
  const runPluginMenu = useCallback(
    (pluginId: string, action: PluginMenuAction) => {
      const fail = (err: unknown): void =>
        setError(t("app.pluginMenuFailed", { error: String(err) }));
      const host: PluginMenuHost = {
        openUrl: (url) => {
          void openWebTarget(url).catch(fail);
        },
        openPanel: (panel) => setSidebar(panel),
        openFile: (path, mode) => {
          void openWorkspaceTarget(path, mode).catch(fail);
        },
        openPlugin: (id) => setPluginManager({ pluginId: id }),
        openPage: (id) => setPluginPageId(id),
      };
      const what = runPluginMenuAction(pluginId, action, host);
      console.info("[plugin-menu]", pluginId, what);
    },
    [setError, t],
  );

  const sendMessage = useCallback(async (
    overrideText?: string,
    options?: { voiceUser?: boolean },
  ) => {
    if (backupExporting) return;

    // Timer/proactive resumes pass `overrideText` without `voiceUser`; real
    // voice dictation is a user utterance (counts as speaking, resolves `@`
    // mentions, follows the bottom) and must not be misread as auto-resume.
    const isVoiceUser = options?.voiceUser === true;
    const autoResume = overrideText !== undefined && !isVoiceUser;
    const rawText = (overrideText ?? input).trim();
    // A built-in slash command typed as the whole draft runs instead of being
    // sent: `/plan` toggles plan mode, `/research` research mode. Only a real
    // composer send — `overrideText` is an automatic resume, never a command.
    if (overrideText === undefined) {
      const command = builtinSlashCommandOf(rawText);
      if (command) {
        setInput("");
        runBuiltinSlashCommand(command.name);
        return;
      }
    }
    const isStreamingNow = isVoiceUser ? streamingRef.current : streaming;
    if (!rawText || isStreamingNow) return;

    // An automatic resume (a timer, the proactive layer) is not the user
    // answering, so only a typed or pasted message ends the ignore streak.
    if (!autoResume) {
      const answered = noteUserSpoke(initiativeStateRef.current, Date.now());
      initiativeStateRef.current = answered;
      saveInitiativeState(answered);
      setInitiativeState(answered);
    }

    // The conversation is starting, so a maintenance report bubble has done
    // its job; it must not reappear over a later empty chat.
    setDreamResult(null);

    // Sending is an explicit "show me what happens next": re-arm the follow so
    // the new turn is pinned into view even if the user was reading further
    // up. A timer resume is not a user action and leaves the view alone.
    if (!autoResume) followBottomRef.current = true;

    // `@path#lines` mentions are materialised here: the token stays in the body
    // (the model then sees which file was quoted) while the content travels
    // through the normal attachment pipeline.
    //
    // Resolving a PDF mention is a real conversion, so its progress is shown
    // while this await runs — the turn only appears once everything is read.
    let mentionResult: MentionResolution = { attachments: [], problems: [], handoff: [] };
    if (!autoResume) {
      try {
        mentionResult = await resolveFileMentions(
          rawText,
          selectedMetadata,
          setMentionProgress,
        );
      } finally {
        setMentionProgress(null);
      }
    }
    const messageAttachments = mentionResult.attachments;

    // The draft already carries the short `@@<name>` form, so the message that
    // reaches the model holds no `.data/tmp` path that reads as "open this
    // file"; a hand-typed long form is collapsed to the same shape here.
    const messageText = canonicalTmpMentions(rawText);

    // `+agent` selections only travel with a conversation that has no reply
    // yet; after that the frozen snapshot in the database speaks for itself —
    // the same rule the backend repeats. Matching the backend's "no assistant
    // row" test (rather than `messages.length === 0`) also covers retrying a
    // first message that failed before the snapshot was written. A timer
    // resume is not a user send, and a token the user deleted from the draft is
    // no longer a selection.
    const embeddedAgentIds =
      !autoResume && !messages.some((m) => m.role === "assistant")
        ? embeddedAgents
            .filter((agent) => hasAgentToken(messageText, agent.token))
            .map((agent) => agent.id)
        : undefined;

    // The composer `#` sub-workspace travels with that same first send: the
    // backend freezes it into `session_meta.sub_workspace` by first write, and
    // every later turn reads the stored folder instead. A token the user
    // deleted from the draft is no longer a choice.
    const draftSubWorkspace = firstSubWorkspaceToken(messageText);
    const subWorkspaceForSend =
      !autoResume &&
      !messages.some((m) => m.role === "assistant") &&
      hasSubWorkspaceToken(messageText, draftSubWorkspace)
        ? draftSubWorkspace
        : undefined;
    // Remember it here too: the draft is cleared below, and the `@` list has to
    // keep offering files from that folder for the rest of the conversation.
    if (subWorkspaceForSend) setPinnedSubWorkspace(subWorkspaceForSend);
    if (embeddedAgentIds && embeddedAgentIds.length > 0) {
      // The backend freezes the roles on this send; mirror them here so the
      // status bar above the field is already right on the first turn — the
      // per-session fetch ran before the snapshot existed.
      setSessionRoles(
        embeddedAgents
          .filter((agent) => embeddedAgentIds.includes(agent.id))
          .map((agent) => ({
            id: agent.id,
            name: agent.name,
            description: agent.description,
            // The token the composer offered — the same spelling the backend
            // snapshots, so the bubble hides it before the fetch answers.
            token: agent.token,
            prompt: "",
          })),
      );
    }

    // A mention the model cannot read arrives as a path only (see
    // `resolveFileMentions`): its token is rewritten in place to the plain
    // workspace path (`@@parts.bin` → `.data/tmp/parts.bin`), which a tool
    // opens verbatim, and nothing is appended — an instruction paragraph would
    // belong to the user turn and replay with the transcript on every request.
    const sentText = pathOnlyMentions(messageText, mentionResult.handoff);

    // The message's `content` is built in one place (`messageParts.ts`), which
    // decides the part type from the payload and never emits a `file` part — a
    // gateway that reads text and images only answers one with an upstream
    // `invalid_request_error` and fails the whole turn.
    const apiContent = partsForContent(sentText, messageAttachments);
    const userAttachments = messageAttachments.length > 0 ? messageAttachments : undefined;
    setPendingRetryMessageId(null);

    const userMsg: Message = {
      id: crypto.randomUUID(),
      role: "user",
      // Send the structured multimodal content (text + image_url + file parts)
      // so the LLM request includes the attachments. `ChatMessage.tsx` reads
      // the text portion via `contentToText` and renders attachment chips
      // from `message.attachments`, so no separate "display content" is
      // needed here.
      content: apiContent,
      ...(userAttachments ? { attachments: userAttachments } : {}),
    };
    const assistantId = crypto.randomUUID();
    const assistantMsg: Message = { id: assistantId, role: "assistant", content: "", streaming: true };
    currentAssistantMessageIdRef.current = assistantId;
    currentToolCallsRef.current = [];
    streamAnchorRef.current = 0;
    pendingAgentTokensRef.current.clear();
    currentMbusIdRef.current = null;
    currentInjectionsRef.current = [];
    hasRunningToolCallRef.current = false;
    setBackgroundTasks([]);
    setBackgroundWaiting(0);
    // Multi-session: the turn's own id, published when the request fires, is
    // what a handoff uses to publish the running turn into a background
    // driver (and what re-attachment later keys on).
    currentTurnIdRef.current = null;
    currentUserMsgIdRef.current = userMsg.id;

    // The mounted window is left exactly as it is: the user is at the bottom,
    // the new rows land at its end, and the older turns keep loading on scroll.
    setMessages((prev) => [...prev, userMsg, assistantMsg]);
    // An auto-resume must not discard a draft the user is still composing.
    if (!autoResume) {
      setInput("");
      // Sending clears the draft, so a composer popup it opened must close
      // too: Enter can send while a popup is visible (an empty result list
      // leaves the key unclaimed), and a stale popup would hang over the turn.
      setMentionState({ open: false, query: "", start: 0 });
      setSlashState({ open: false, query: "", start: 0 });
    }
    streamingRef.current = true;
    setStreaming(true);
    setError(null);
    if (mentionResult.problems.length > 0) {
      // Unresolvable mentions never block the message: the text is still sent,
      // the notice says which references were not attached.
      setError(mentionResult.problems.join("\n"), "warning");
    }
    // A new request starts with no token figures yet — the composer band must
    // report a pending gauge until this request's `chat-usage` arrives.
    setUsageReady(false);
    // Open this turn's statistics record; the footer under the finished reply
    // reads it back.
    beginTurnStats();

    // The turn's context is the *stored* transcript, so the row this turn ends
    // at has to exist before the request goes out: `chat_completion` is handed
    // its id and reads the conversation itself (`src-tauri/src/turn_context.rs`)
    // instead of receiving every message here. That is what keeps a long
    // conversation from crossing the IPC on each turn.
    let writeError = "";
    const turnWrite = saveHistory(
      sessionId,
      "user",
      serializeContentForDb(apiContent),
      undefined,
      undefined,
      userAttachments,
    ).then((dbId) => {
      setMessages((prev) =>
        prev.map((m) => (m.id === userMsg.id ? { ...m, dbId } : m))
      );
      return dbId;
    }).catch((err) => {
      writeError = String(err);
      console.error(err);
      return undefined;
    });
    pendingTurnWriteRef.current = turnWrite;

    // This conversation now runs with this pair: remember it, so leaving and
    // coming back (with the turn still running, or already over) restores it
    // instead of the model the other conversation picked.
    sessionSettingsRef.current.set(sessionId, {
      model: selectedModel,
      effort: reasoningEfforts[selectedModel] ?? "",
    });

    let accumulatedContent = "";
    let accumulatedReasoning = "";

    // A turn whose own message could not be stored has no context to run on —
    // the model would answer the previous question. Drop the bubbles, hand the
    // draft back and say why, rather than send a truncated history.
    const contextRowId = await turnWrite;
    if (contextRowId === undefined) {
      setMessages((prev) => prev.filter((m) => m.id !== userMsg.id && m.id !== assistantId));
      setStreaming(false);
      setInput(rawText);
      setError(t("app.turnWriteFailed", { error: writeError }));
      return;
    }

    // Tokens arrive tens per second; the live row commits once per commit
    // window (55 ms — half the reply's 110 ms flush, see `utils/turnFlush.ts`).
    // The accumulators above stay synchronous (a tool row stamps its anchor
    // from `streamAnchorRef`), only the state commit is deferred. A commit
    // that outlived its turn is dropped by the ref guard: Stop, a handoff and
    // the terminal handlers all clear `currentAssistantMessageIdRef` first.
    const turnFlush = createTurnStreamCoalescer(() => {
      if (currentAssistantMessageIdRef.current !== assistantId) return;
      setBackgroundWaiting(0);
      setMessages((prev) =>
        prev.map((m) =>
          m.id !== assistantId
            ? m
            : {
                ...m,
                content: accumulatedContent,
                ...(accumulatedReasoning
                  ? { reasoning_content: accumulatedReasoning }
                  : {}),
              }
        )
      );
    });

    const cleanup = await chatCompletion([], activeSkillIds, sessionId, selectedModel, {
      onToken(token) {
        accumulatedContent += token;
        // Never surface a control marker: both are the last thing the model
        // writes, so trimming one the moment it completes keeps the live
        // bubble identical to the settled one.
        accumulatedContent = stripTrailingControlMarkers(accumulatedContent);
        // The anchor a tool row opened from here on is stamped with.
        streamAnchorRef.current = accumulatedContent.length;
        if (hasRunningToolCallRef.current) {
          hasRunningToolCallRef.current = false;
          // One-off per round: the answer's first token ends the main agent's
          // own step. Kept synchronous — a tool row announced before the next
          // frame must not be swept into a deferred settle. A sub-agent row /
          // planner row keeps its own status until its terminal event arrives.
          setMessages((prev) =>
            prev.map((m) =>
              m.id !== assistantId
                ? m
                : {
                    ...m,
                    tool_calls: (m.tool_calls ?? []).map((e) =>
                      isActiveStatus(e.status) &&
                      e.kind !== "agent" &&
                      e.kind !== "planner"
                        ? settleInFlight(e, "done")
                        : e
                    ),
                  }
            )
          );
        }
        turnFlush.touch();
      },
      onReasoningToken(token) {
        accumulatedReasoning += token;
        turnFlush.touch();
      },
      onRetry({ content, reasoning }) {
        // A frame scheduled by the failed attempt's last tokens is applied
        // first; the rewind below then supersedes the row it wrote.
        turnFlush.flush();
        // The failed attempt's tokens were appended verbatim, so dropping its
        // exact tail restores the accumulator to the pre-request state; the
        // retry then re-streams the whole response. A tail that does not
        // match (should not happen) is left in place rather than guessed at.
        // The backend's attempt text still carries the control markers the
        // live accumulator already dropped — compare against the same form.
        const tail = stripControlMarkers(content);
        if (tail && accumulatedContent.endsWith(tail)) {
          accumulatedContent = accumulatedContent.slice(
            0,
            accumulatedContent.length - tail.length
          );
        }
        if (reasoning && accumulatedReasoning.endsWith(reasoning)) {
          accumulatedReasoning = accumulatedReasoning.slice(
            0,
            accumulatedReasoning.length - reasoning.length
          );
        }
        // The rewind moved the body back: rows opened next anchor there.
        streamAnchorRef.current = accumulatedContent.length;
        setMessages((prev) =>
          prev.map((m) =>
            m.id === assistantId
              ? { ...m, content: accumulatedContent, reasoning_content: accumulatedReasoning }
              : m
          )
        );
      },
      onDone() {
        // The terminal write below owns the row: drop a frame the last tokens
        // scheduled, so it cannot overwrite `streaming: false`.
        turnFlush.cancel();
        setBackgroundWaiting(0);
        // Close the turn's statistics before persisting: the footer under the
        // finished reply and the stored row must show the same figures.
        const turnUsage = settleTurnStats();
        // Settle the still-running steps before persisting: the transcript
        // must never carry a live entry into the history (it would spin, or sit
        // "queued", forever once the chat is reloaded) — `settleInFlight` says
        // what each state becomes.
        const finalToolCalls = settleToolCalls(currentToolCallsRef.current, "done");
        // Control markers never reach the transcript or the persisted row
        // (belt and braces — `onToken` already drops the trailing form).
        accumulatedContent = stripControlMarkers(accumulatedContent);
        // The user may be elsewhere (minimized, another window): settle the
        // turn with a desktop notification card. A `[System]` status line is
        // not the reply — never let it become the notification's title.
        notifyTurnSettled(true, notifyTitle(accumulatedContent), notifyWhenHiddenRef.current, sessionId);
        // Deliveries are stored on the assistant row: one turn is one row, and
        // the reply was generated after the model saw them.
        const deliveredInjections = currentInjectionsRef.current;
        saveHistory(
          sessionId,
          "assistant",
          accumulatedContent,
          finalToolCalls.length > 0 ? JSON.stringify(finalToolCalls) : undefined,
          accumulatedReasoning || undefined,
          undefined,
          deliveredInjections.length > 0 ? JSON.stringify(deliveredInjections) : undefined,
          undefined,
          undefined,
          turnUsage,
          currentTurnIdRef.current ?? undefined,
        )
          .then((dbId) => {
            setMessages((prev) =>
              prev.map((m) => (m.id === assistantId ? { ...m, dbId } : m))
            );
          })
          .catch(console.error);
        setMessages((prev) => {
          return prev
            .filter((m) => !m.id.startsWith("agent-progress-"))
            .map((m) => {
              if (m.id === assistantId) return { ...m, content: accumulatedContent, streaming: false, ...(finalToolCalls?.length ? { tool_calls: finalToolCalls } : {}), ...(turnUsage ? { usage_meta: turnUsage } : {}) };
              return m;
            });
        });
        setAgentStatuses({});
        hasRunningToolCallRef.current = false;
        // Whatever never reached a request is sent as the next user turn.
        flushUndeliveredInjections(sessionId);
        currentAssistantMessageIdRef.current = null;
        currentToolCallsRef.current = [];
        pendingAgentTokensRef.current.clear();
        setStreaming(false);
        cleanupRef.current = null;
      },
      onError(err) {
        // The failure row below is the terminal write: a pending frame must not
        // put the latest content back over it.
        turnFlush.cancel();
        // The user may be elsewhere (minimized, another window): report the
        // failure with a desktop notification card. Cancelled turns are
        // filtered inside — the user already knows they stopped it.
        notifyTurnSettled(false, err, notifyWhenHiddenRef.current, sessionId, [
          // A failed turn can be retried from the card — the same retry the
          // failed message's own button runs.
          { id: "retry", label: t("common.retry") },
        ]);
        // A failed turn still ran for some time and spent tokens; keep the
        // figures on the row instead of dropping them.
        const turnUsage = settleTurnStats();
        // A step that was still running when the turn failed never completed:
        // settle it so the group does not keep a spinner spinning forever.
        // A task killed by a failing turn is not itself a failed task, and a
        // step that never started is not a failure either (see `settleInFlight`).
        const settledToolCalls = settleToolCalls(currentToolCallsRef.current, "error");
        // The transcript holds no failure row any more, so a turn that can
        // still be pushed forward offers "continue" from the notice.
        // Control markers are signals; never persist them or seed the
        // "continue" action with them.
        accumulatedContent = stripControlMarkers(accumulatedContent);
        setError(
          err,
          "error",
          resumeAction(
            t("chat.continue"),
            accumulatedContent,
            accumulatedReasoning,
            settledToolCalls.length,
            () => continueUnfinishedRef.current(),
          ),
        );
        setMessages((prev) =>
          prev
            .filter((m) => !m.id.startsWith("agent-progress-"))
            .map((m) =>
              m.id === assistantId
                ? {
                    ...m,
                    error: err,
                    content: accumulatedContent,
                    status: "error" as const,
                    streaming: false,
                    ...(settledToolCalls.length ? { tool_calls: settledToolCalls } : {}),
                    ...(turnUsage ? { usage_meta: turnUsage } : {}),
                  }
                : m
            )
        );
        // Persist the partial turn (if any) so refreshing or reopening the
        // session does not discard what was already generated. The error text
        // is stored separately and is never replayed as model content.
        const deliveredInjections = currentInjectionsRef.current;
        if (shouldPersistPartial(accumulatedContent, accumulatedReasoning, settledToolCalls)) {
          pendingTurnWriteRef.current = saveHistory(
            sessionId,
            "assistant",
            accumulatedContent,
            settledToolCalls.length > 0 ? JSON.stringify(settledToolCalls) : undefined,
            accumulatedReasoning || undefined,
            undefined,
            deliveredInjections.length > 0 ? JSON.stringify(deliveredInjections) : undefined,
            err,
            "error",
            turnUsage,
            currentTurnIdRef.current ?? undefined,
          )
            .then((dbId) => {
              setMessages((prev) =>
                prev.map((m) => (m.id === assistantId ? { ...m, dbId } : m))
              );
            })
            .catch(console.error);
        }
        setPendingRetryMessageId(userMsg.id);
        setAgentStatuses({});
        hasRunningToolCallRef.current = false;
        // Whatever never reached a request is sent as the next user turn.
        flushUndeliveredInjections(sessionId);
        currentAssistantMessageIdRef.current = null;
        currentToolCallsRef.current = [];
        pendingAgentTokensRef.current.clear();
        setStreaming(false);
        cleanupRef.current = null;
      },
    }, useAgentsEnabled, autoPlanEnabled, embeddedAgentIds, currentTurnIdRef, false, contextRowId, subWorkspaceForSend, isVoiceUser);

    cleanupRef.current = cleanup;
    abandonTurnRef.current = cleanup.abandon;
  }, [input, messages, streaming, backupExporting, activeSkillIds, sessionId, selectedModel, reasoningEfforts, selectedMetadata, useAgentsEnabled, autoPlanEnabled, embeddedAgents, runBuiltinSlashCommand, t, flushUndeliveredInjections, beginTurnStats, settleTurnStats]);
  const sendMessageRef = useRef(sendMessage);
  sendMessageRef.current = sendMessage;

  /**
   * Start the silent evolution-maintenance pass from the empty-state face.
   * The command returns as soon as the backend claimed the run; the terminal
   * `evolution-maintenance-state` event clears `dreamState`.
   */
  const startDream = useCallback(async () => {
    if (!selfEvolutionMode || dreamState === "running" || streaming || backupExporting) {
      return;
    }
    setDreamGlyphs(makeDreamGlyphs());
    lastDreamClickRef.current = 0;
    setDreamState("running");
    setDreamProgress({ phase: "inventory", round: 1, toolCalls: 0 });
    setDreamResult(null);
    try {
      await startEvolutionMaintenance(selectedModel);
    } catch (err) {
      // A concurrent run (another window, or a state race) is already napping:
      // restore that state instead of pretending the start failed.
      try {
        if (await getEvolutionMaintenanceState()) return;
      } catch {
        /* fall through to the warning */
      }
      setDreamState("idle");
      setDreamProgress(null);
      setError(t("app.dream.failed", { error: String(err) }), "warning");
    }
  }, [
    selfEvolutionMode,
    dreamState,
    streaming,
    backupExporting,
    selectedModel,
    setError,
    t,
  ]);

  /** Double-click on the napping face: stop the running pass. */
  const stopDream = useCallback(async () => {
    if (dreamState !== "running") return;
    try {
      await stopEvolutionMaintenance();
    } catch (err) {
      console.error("Failed to stop evolution maintenance", err);
    }
  }, [dreamState]);

  /** Click on the result bubble: drop it and restore the greeting. */
  const dismissDreamResult = useCallback(() => {
    setDreamResult(null);
  }, []);

  const handleDreamClick = useCallback(
    (event: React.MouseEvent<HTMLButtonElement>) => {
      if (dreamState === "running") {
        // Keyboard activation has detail === 0 and is the accessible stop.
        if (event.detail === 0) {
          void stopDream();
          return;
        }
        // Two clicks inside the double-click window stop the pass. The first
        // click only arms the timer, so a double-click on the *hopping* face
        // (whose first click just started the pass) never cancels it.
        const now = Date.now();
        if (now - lastDreamClickRef.current <= 320) {
          lastDreamClickRef.current = 0;
          void stopDream();
        } else {
          lastDreamClickRef.current = now;
        }
        return;
      }
      void startDream();
    },
    [dreamState, startDream, stopDream],
  );

  /**
   * Resume a partial reply. The normal send path keeps interrupted assistant
   * messages that still have visible output, so the model sees what it had
   * already reasoned/generated and continues instead of starting over.
   */
  const continueUnfinishedReply = useCallback(() => {
    if (streaming) return;
    void sendMessage(t("app.continueUnfinished"));
  }, [streaming, sendMessage, t]);

  // Handed to the failure notice, which is built before this callback exists.
  useEffect(() => {
    continueUnfinishedRef.current = continueUnfinishedReply;
  }, [continueUnfinishedReply]);

  /** Sessions whose background resume failed: until when, and how often. */
  const autoPromptBlockedRef = useRef(new Map<string, { until: number; tries: number }>());

  /** Hold one session's resume back, with a widening gap between attempts. */
  const blockAutoPrompt = useCallback(
    (sid: string) => {
      const tries = (autoPromptBlockedRef.current.get(sid)?.tries ?? 0) + 1;
      if (tries > AUTO_RESUME_MAX_TRIES) {
        autoPromptBlockedRef.current.delete(sid);
        return;
      }
      autoPromptBlockedRef.current.set(sid, { until: Date.now() + 15000 * tries, tries });
      window.setTimeout(() => {
        autoPromptBlockedRef.current.delete(sid);
        // Re-runs the flush effect: the prompt is still queued and its chat is
        // no longer held back.
        bumpDrivers();
      }, 15000 * tries);
    },
    [bumpDrivers]
  );

  /**
   * Open a turn in a conversation the user is not looking at.
   *
   * Every automatic continuation (a fired timer, an injection the model never
   * saw) used to fire only for the active chat: the prompt waited in the queue
   * for the user to come back, so a conversation that had suspended its goal
   * for a timer simply stopped and the goal was never finished. The driver
   * machinery already runs a turn nobody watches, so this joins the two: the
   * driver is armed with the turn's id BEFORE the request fires (not one token
   * can be missed), owns the transcript, and persists the reply exactly like
   * the foreground would.
   *
   * `started`  — the request is out and a driver owns it.
   * `attached` — a turn was already running there without an owner in this
   *              webview; it is attached now, and the caller keeps the prompt
   *              until that turn settles.
   * `failed`   — nothing was started (no model, admission refused, the request
   *              threw). A failure the backend did accept shows up as an error
   *              row in that conversation instead.
   */
  const startBackgroundTurn = useCallback(
    async (
      sid: string,
      text: string,
      /**
       * Called when nothing started, so the prompt keeps its place instead of
       * vanishing with the call. A refused turn produces no event and no row of
       * its own: the refusal is the `admission` answer, and it is handed back
       * here the moment it arrives.
       */
      onRefused: () => void
    ): Promise<"started" | "attached" | "failed"> => {
      const refuse = (): "failed" => {
        onRefused();
        return "failed";
      };
      const raw = text.trim();
      if (!raw) return refuse();
      // The visible chat is the foreground's business, and a session that
      // already has an owner here must not get a second turn: an ordinary send
      // stops the previous one, and this is not the user asking for that.
      if (sid === sessionIdRef.current || driversRef.current.has(sid)) return refuse();
      if (attachingRef.current.has(sid)) return "attached";

      const task = (async (): Promise<"started" | "attached" | "failed"> => {
        // A turn the backend still runs is mirrored, never superseded.
        const live = await getTurnSnapshot(sid).catch(() => null);
        if (live) {
          return (await ensureDriverFor(sid).catch(() => null)) ? "attached" : refuse();
        }

        // The newest page, not the whole conversation: this becomes the driver's
        // transcript (what the frame shows when the reader switches to it), and
        // the model's context is read from the same table by the turn itself.
        const tail = await loadSessionMessagePage(sid).catch(() => null);
        const persisted = recordsToMessages(tail?.messages ?? []);
        // The conversation's own model, not this window's pick: a resume has to
        // run on the pair the conversation was started with (a pinned model
        // refuses anything else). Only a chat this window has never seen needs
        // the database for it.
        let model = sessionSettingsRef.current.get(sid)?.model ?? "";
        if (!model) {
          model = (await getSessionModel(sid).catch(() => null)) ?? "";
          if (model) {
            sessionSettingsRef.current.set(sid, {
              model,
              effort: sessionSettingsRef.current.get(sid)?.effort ?? "",
            });
          }
        }

        const apiContent = partsForContent(raw, []);
        const userMsg: Message = { id: crypto.randomUUID(), role: "user", content: apiContent };
        const assistantId = crypto.randomUUID();
        const assistantMsg: Message = {
          id: assistantId,
          role: "assistant",
          content: "",
          streaming: true,
        };
        // The user row is stored before the turn starts, exactly like a typed
        // message: the conversation has to read as a real exchange afterwards.
        const dbId = await saveHistory(sid, "user", serializeContentForDb(apiContent)).catch(
          () => undefined
        );
        // That row is also the turn's context (`contextRowId`): the backend reads
        // the conversation up to it. A write that failed would leave the model
        // answering the previous question, so the send is refused instead.
        if (dbId === undefined) return refuse();
        userMsg.dbId = dbId;

        const messagesForTurn = [...persisted, userMsg, assistantMsg];

        const turnId = newTurnId();
        const driver = new BackgroundTurnDriver(driverHost, sid, turnId);
        await driver.subscribe();
        driver.arm({
          sessionId: sid,
          turnId,
          assistantId,
          messages: messagesForTurn,
          content: "",
          reasoning: "",
          toolCalls: [],
          injections: [],
          pendingInjections: [],
          stats: {
            started_at: Date.now(),
            prompt: 0,
            completion: 0,
            total: 0,
            cached: 0,
            cache_reported: false,
            reasoning_ms: 0,
            reasoning_reported: false,
          },
        });
        wireDriver(sid, driver);

        // Nothing is inferred here any more: the backend answers whether the
        // turn started. A refusal means no turn ever existed — no token, no
        // row — so the driver armed for it is dropped and the user row written
        // for the prompt is taken back; the retry then writes exactly one of
        // each instead of leaving a phantom exchange behind.
        let refusedAtStart = false;
        try {
          const handle = await chatCompletion(
            [],
            activeSkillIds,
            sid,
            model || undefined,
            {
              onToken() {},
              onDone() {},
              onStart(outcome) {
                if (outcome.kind === "admission") refusedAtStart = true;
              },
              onError(err: string, wasRefused?: boolean) {
                // A refusal has no turn to settle: the branch below hands it
                // back. Anything else is a real turn dying mid-reply, and the
                // conversation records why.
                if (wasRefused) return;
                driver.settleExternally("error", err);
              },
            },
            useAgentsEnabled,
            autoPlanEnabled,
            undefined,
            { current: turnId },
            // The driver owns the transcript and no bubble is live, so the
            // humanising cadence would be work nobody sees.
            true,
            dbId,
          );
          if (refusedAtStart) {
            unwireDriver(sid, driver);
            if (dbId !== undefined) {
              await deleteMessage(dbId).catch(() => undefined);
            }
            return refuse();
          }
          // The driver settles the turn; this handle only holds the request's
          // own listeners, and they must not outlive it.
          if (driver.isSettled()) handle();
          else driver.onSettled(() => handle());
        } catch (err) {
          driver.settleExternally("error", String(err));
          return "failed";
        }
        return "started";
      })();

      // Reserve the session, so a switch or the reconcile sweep cannot build a
      // second view of the same turn while this one is still being armed.
      attachingRef.current.set(sid, task.then(() => null));
      try {
        return await task;
      } finally {
        attachingRef.current.delete(sid);
      }
    },
    [
      activeSkillIds,
      autoPlanEnabled,
      driverHost,
      ensureDriverFor,
      unwireDriver,
      useAgentsEnabled,
      wireDriver,
    ]
  );

  // Continue the conversation from a fired timer — or deliver an injection
  // that arrived after the turn's last request — once its own chat is idle.
  // The prompt goes out as a new user turn, so the assistant continues with the
  // full history. One prompt at a time keeps the turn order intact when several
  // queue together, and a prompt whose chat is not the active one opens that
  // chat's own turn: waiting for the user to come back is exactly what made a
  // background goal stop mid-way.
  useEffect(() => {
    if (backupExporting || pendingAutoPrompts.length === 0) return;
    const now = Date.now();
    const index = pendingAutoPrompts.findIndex((prompt) => {
      // A conversation whose turn runs here (foreground or driver) is busy:
      // sending now would open a second turn and supersede the running one
      // (the registry stops it).
      if (driversRef.current.has(prompt.session_id)) return false;
      // A start that just failed waits for its own retry, so this effect
      // re-running on the queue change cannot spin on the same failure.
      const blocked = autoPromptBlockedRef.current.get(prompt.session_id);
      if (blocked && blocked.until > now) return false;
      // The active chat still has to be idle; another chat's prompt leaves the
      // reply the user is watching alone.
      if (prompt.session_id === sessionId) return !streaming;
      return true;
    });
    if (index < 0) return;
    const next = pendingAutoPrompts[index];
    // Consumed before the (async) start: one prompt must never open two turns.
    setPendingAutoPrompts((prev) => prev.filter((_, i) => i !== index));

    if (next.session_id === sessionId) {
      void sendMessage(next.text);
      return;
    }

    // A resume that started nothing puts the prompt back and holds it off for
    // a while. A refusal that only shows up afterwards (the driver settling
    // empty) comes through the same path, so both are handled in one place.
    const requeue = () => {
      setPendingAutoPrompts((prev) => (prev.includes(next) ? prev : [...prev, next]));
      blockAutoPrompt(next.session_id);
    };
    void startBackgroundTurn(next.session_id, next.text, requeue).then((result) => {
      if (result === "started") {
        // The chat resumed on its own: the "a timer fired" card has done its
        // job, and leaving it there would invite a manual send of the very
        // prompt that just went out.
        autoPromptBlockedRef.current.delete(next.session_id);
        setTimerNotice((current) =>
          current && (current.session_id ?? "") === next.session_id ? null : current
        );
        return;
      }
      // `attached`: a turn is already running there, so the prompt keeps its
      // place and fires when that turn settles (which bumps the driver version,
      // re-running this effect). `failed` already went through `requeue`.
      if (result === "attached") {
        setPendingAutoPrompts((prev) => (prev.includes(next) ? prev : [...prev, next]));
      }
    });
    // `driversVersion` is in the deps because a prompt parked for a session
    // whose turn runs in a driver only becomes sendable when that driver
    // settles, and settling bumps the version without touching any of the
    // other inputs — without it the queue kept the prompt forever.
  }, [
    pendingAutoPrompts,
    streaming,
    backupExporting,
    sendMessage,
    startBackgroundTurn,
    blockAutoPrompt,
    sessionId,
    driversVersion,
    bumpDrivers,
  ]);

  const retryPendingUserMessage = useCallback(async () => {
    if (streaming || !pendingRetryMessageId || retryingRef.current) return;

    // A retry regenerates the last answer, so the user message it belongs to is
    // the cut-off: everything the failed attempt produced after it — assistant
    // replies, transient progress rows — goes away before the new request. It
    // has to leave the database too, not only the transcript, otherwise a
    // reload would bring the failed rows back next to the retried reply.
    const retryIndex = messages.findIndex((m) => m.id === pendingRetryMessageId);
    if (retryIndex < 0) return;
    const retryBase = messages.slice(0, retryIndex + 1);
    const retriedUser = retryBase[retryBase.length - 1];
    const discarded = messages.slice(retryIndex + 1);

    // Freeze the retry button (and the composer) while the cleanup runs: the
    // request is not streaming yet, so `streaming` cannot be the only guard.
    retryingRef.current = true;
    streamingRef.current = true;
    setStreaming(true);
    setError(null);
    try {
      // A failed turn persists its partial reply asynchronously. Truncating
      // before that insert lands would leave the row behind, so wait for the
      // turn's last history write first.
      const pendingWrite = pendingTurnWriteRef.current;
      if (pendingWrite) await pendingWrite.catch(() => undefined);
      pendingTurnWriteRef.current = null;
      if (retriedUser.dbId !== undefined) {
        await deleteMessagesAfter(sessionId, retriedUser.dbId);
      } else {
        // The user row never reached the database: remove whatever the failed
        // attempt did persist, so it cannot reappear on the next load.
        const orphaned = discarded
          .map((m) => m.dbId)
          .filter((id): id is number => id !== undefined);
        if (orphaned.length > 0) {
          await Promise.all(orphaned.map((id) => deleteMessage(id)));
        }
      }
    } catch (err) {
      // Nothing has been removed from the transcript yet, so the retry can be
      // pressed again once the cause is fixed.
      retryingRef.current = false;
      setStreaming(false);
      setError(t("app.deleteFailed", { error: String(err) }));
      return;
    }
    retryingRef.current = false;

    const assistantId = crypto.randomUUID();
    const assistantMsg: Message = { id: assistantId, role: "assistant", content: "", streaming: true };
    currentAssistantMessageIdRef.current = assistantId;
    currentToolCallsRef.current = [];
    streamAnchorRef.current = 0;
    pendingAgentTokensRef.current.clear();
    currentMbusIdRef.current = null;
    currentInjectionsRef.current = [];
    hasRunningToolCallRef.current = false;
    setBackgroundTasks([]);
    setBackgroundWaiting(0);
    // Multi-session: same rule as `sendMessage` — the minted turn id feeds a
    // later handoff to a background driver.
    currentTurnIdRef.current = null;
    currentUserMsgIdRef.current = retriedUser.id;

    followBottomRef.current = true;
    // Atomic replacement: the failed rows are already gone from the database,
    // so they must leave the transcript at the same moment — not `prev` plus
    // the new bubble, which would leave the old failure visible.
    setMessages([...retryBase, assistantMsg]);
    // A new request starts with no token figures yet — the composer band must
    // report a pending gauge until this request's `chat-usage` arrives.
    setUsageReady(false);
    // A retry is a new turn: its own duration and token totals.
    beginTurnStats();

    // Same rule as `sendMessage`: the retried turn belongs to this
    // conversation with this pair.
    sessionSettingsRef.current.set(sessionId, {
      model: selectedModel,
      effort: reasoningEfforts[selectedModel] ?? "",
    });

    // The retried message has to be a stored row: the turn's context is read
    // from the transcript (see `contextRowId`), and a first send whose row never
    // landed is exactly what this retry can repair on the way — the row is also
    // what a reload expects to find.
    let contextRowId = retriedUser.dbId;
    if (contextRowId === undefined) {
      try {
        const stored = await saveHistory(
          sessionId,
          "user",
          serializeContentForDb(retriedUser.content),
          undefined,
          undefined,
          retriedUser.attachments,
        );
        contextRowId = stored;
        setMessages((prev) =>
          prev.map((m) => (m.id === retriedUser.id ? { ...m, dbId: stored } : m)),
        );
      } catch (err) {
        setStreaming(false);
        setError(t("app.turnWriteFailed", { error: String(err) }));
        return;
      }
    }

    let accumulatedContent = "";
    let accumulatedReasoning = "";

    // Same cadence as `sendMessage`: commit the live row once per commit
    // window, keep the accumulators and the anchor synchronous, and let the
    // ref guard drop a commit whose turn is already over.
    const turnFlush = createTurnStreamCoalescer(() => {
      if (currentAssistantMessageIdRef.current !== assistantId) return;
      setBackgroundWaiting(0);
      setMessages((prev) =>
        prev.map((m) =>
          m.id !== assistantId
            ? m
            : {
                ...m,
                content: accumulatedContent,
                ...(accumulatedReasoning
                  ? { reasoning_content: accumulatedReasoning }
                  : {}),
              }
        )
      );
    });

    const cleanup = await chatCompletion([], activeSkillIds, sessionId, selectedModel, {
      onToken(token) {
        accumulatedContent += token;
        // Never surface a control marker: both are the last thing the model
        // writes, so trimming one the moment it completes keeps the live
        // bubble identical to the settled one.
        accumulatedContent = stripTrailingControlMarkers(accumulatedContent);
        // The anchor a tool row opened from here on is stamped with.
        streamAnchorRef.current = accumulatedContent.length;
        if (hasRunningToolCallRef.current) {
          hasRunningToolCallRef.current = false;
          // Same one-off settle as the first-turn handler, kept synchronous
          // so a step announced before the next frame is not swept in.
          setMessages((prev) =>
            prev.map((m) =>
              m.id !== assistantId
                ? m
                : {
                    ...m,
                    tool_calls: (m.tool_calls ?? []).map((e) =>
                      isActiveStatus(e.status) &&
                      e.kind !== "agent" &&
                      e.kind !== "planner"
                        ? settleInFlight(e, "done")
                        : e
                    ),
                  }
            )
          );
        }
        turnFlush.touch();
      },
      onReasoningToken(token) {
        accumulatedReasoning += token;
        turnFlush.touch();
      },
      onRetry({ content, reasoning }) {
        // Same as the first-turn handler: apply the frame the failed attempt's
        // last tokens scheduled, then let the rewind below supersede it.
        turnFlush.flush();
        // The failed attempt's tokens were appended verbatim, so dropping its
        // exact tail restores the accumulator to the pre-request state; the
        // retry then re-streams the whole response. A tail that does not
        // match (should not happen) is left in place rather than guessed at.
        // The backend's attempt text still carries the control markers the
        // live accumulator already dropped — compare against the same form.
        const tail = stripControlMarkers(content);
        if (tail && accumulatedContent.endsWith(tail)) {
          accumulatedContent = accumulatedContent.slice(
            0,
            accumulatedContent.length - tail.length
          );
        }
        if (reasoning && accumulatedReasoning.endsWith(reasoning)) {
          accumulatedReasoning = accumulatedReasoning.slice(
            0,
            accumulatedReasoning.length - reasoning.length
          );
        }
        // The rewind moved the body back: rows opened next anchor there.
        streamAnchorRef.current = accumulatedContent.length;
        setMessages((prev) =>
          prev.map((m) =>
            m.id === assistantId
              ? { ...m, content: accumulatedContent, reasoning_content: accumulatedReasoning }
              : m
          )
        );
      },
      onDone() {
        // The terminal write below owns the row: drop a frame the last tokens
        // scheduled, so it cannot overwrite `streaming: false`.
        turnFlush.cancel();
        setBackgroundWaiting(0);
        // Close the turn's statistics before persisting: the footer under the
        // finished reply and the stored row must show the same figures.
        const turnUsage = settleTurnStats();
        // A continuation settles its own turn's steps the same way the first
        // turn does: live rows never reach the persisted transcript.
        const finalToolCalls = settleToolCalls(currentToolCallsRef.current, "done");
        // Control markers never reach the transcript or the persisted row
        // (belt and braces — `onToken` already drops the trailing form).
        accumulatedContent = stripControlMarkers(accumulatedContent);
        // The user may be elsewhere (minimized, another window): settle the
        // turn with a desktop notification card. A `[System]` status line is
        // not the reply — never let it become the notification's title.
        notifyTurnSettled(true, notifyTitle(accumulatedContent), notifyWhenHiddenRef.current, sessionId);
        // Deliveries are stored on the assistant row: one turn is one row, and
        // the reply was generated after the model saw them.
        const deliveredInjections = currentInjectionsRef.current;
        saveHistory(
          sessionId,
          "assistant",
          accumulatedContent,
          finalToolCalls.length > 0 ? JSON.stringify(finalToolCalls) : undefined,
          accumulatedReasoning || undefined,
          undefined,
          deliveredInjections.length > 0 ? JSON.stringify(deliveredInjections) : undefined,
          undefined,
          undefined,
          turnUsage,
          currentTurnIdRef.current ?? undefined,
        )
          .then((dbId) => {
            setMessages((prev) =>
              prev.map((m) => (m.id === assistantId ? { ...m, dbId } : m))
            );
          })
          .catch(console.error);
        setMessages((prev) => {
          return prev
            .filter((m) => !m.id.startsWith("agent-progress-"))
            .map((m) => {
              if (m.id === assistantId) return { ...m, content: accumulatedContent, streaming: false, ...(finalToolCalls?.length ? { tool_calls: finalToolCalls } : {}), ...(turnUsage ? { usage_meta: turnUsage } : {}) };
              return m;
            });
        });
        setPendingRetryMessageId(null);
        setAgentStatuses({});
        // Whatever never reached a request is sent as the next user turn.
        flushUndeliveredInjections(sessionId);
        currentAssistantMessageIdRef.current = null;
        currentToolCallsRef.current = [];
        pendingAgentTokensRef.current.clear();
        setStreaming(false);
        cleanupRef.current = null;
      },
      onError(err) {
        // The failure row below is the terminal write: a pending frame must not
        // put the latest content back over it.
        turnFlush.cancel();
        // The user may be elsewhere (minimized, another window): report the
        // failure with a desktop notification card. Cancelled turns are
        // filtered inside — the user already knows they stopped it.
        notifyTurnSettled(false, err, notifyWhenHiddenRef.current, sessionId, [
          // A failed turn can be retried from the card — the same retry the
          // failed message's own button runs.
          { id: "retry", label: t("common.retry") },
        ]);
        // A failed turn still ran for some time and spent tokens; keep the
        // figures on the row instead of dropping them.
        const turnUsage = settleTurnStats();
        // A task killed by a failing turn is not itself a failed task, and a
        // step that never started is not a failure either (see
        // `settleInFlight`).
        const settledToolCalls = settleToolCalls(currentToolCallsRef.current, "error");
        // Same as the first-turn handler: the failure is reported through the
        // notice, and the notice carries the resume action when there is
        // anything left to resume.
        // Control markers are signals; never persist them or seed the
        // "continue" action with them.
        accumulatedContent = stripControlMarkers(accumulatedContent);
        setError(
          err,
          "error",
          resumeAction(
            t("chat.continue"),
            accumulatedContent,
            accumulatedReasoning,
            settledToolCalls.length,
            () => continueUnfinishedRef.current(),
          ),
        );
        setMessages((prev) =>
          prev
            .filter((m) => !m.id.startsWith("agent-progress-"))
            .map((m) =>
              m.id === assistantId
                ? {
                    ...m,
                    error: err,
                    content: accumulatedContent,
                    status: "error" as const,
                    streaming: false,
                    ...(settledToolCalls.length ? { tool_calls: settledToolCalls } : {}),
                    ...(turnUsage ? { usage_meta: turnUsage } : {}),
                  }
                : m
            )
        );
        // Same as the first-turn handler: keep the partial reply on disk so a
        // reload or continuation can use it; the error itself stays UI-only.
        const deliveredInjections = currentInjectionsRef.current;
        if (shouldPersistPartial(accumulatedContent, accumulatedReasoning, settledToolCalls)) {
          pendingTurnWriteRef.current = saveHistory(
            sessionId,
            "assistant",
            accumulatedContent,
            settledToolCalls.length > 0 ? JSON.stringify(settledToolCalls) : undefined,
            accumulatedReasoning || undefined,
            undefined,
            deliveredInjections.length > 0 ? JSON.stringify(deliveredInjections) : undefined,
            err,
            "error",
            turnUsage,
            currentTurnIdRef.current ?? undefined,
          )
            .then((dbId) => {
              setMessages((prev) =>
                prev.map((m) => (m.id === assistantId ? { ...m, dbId } : m))
              );
            })
            .catch(console.error);
        }
        setAgentStatuses({});
        hasRunningToolCallRef.current = false;
        // Whatever never reached a request is sent as the next user turn.
        flushUndeliveredInjections(sessionId);
        currentAssistantMessageIdRef.current = null;
        currentToolCallsRef.current = [];
        pendingAgentTokensRef.current.clear();
        setStreaming(false);
        cleanupRef.current = null;
      },
    }, useAgentsEnabled, autoPlanEnabled, undefined, currentTurnIdRef, false, contextRowId);

    cleanupRef.current = cleanup;
    abandonTurnRef.current = cleanup.abandon;
  }, [messages, streaming, pendingRetryMessageId, activeSkillIds, sessionId, selectedModel, reasoningEfforts, useAgentsEnabled, autoPlanEnabled, t, flushUndeliveredInjections, beginTurnStats, settleTurnStats]);

  // Handed to the notification card's Retry button, which is wired before this
  // callback exists.
  useEffect(() => {
    retryFailedTurnRef.current = () => void retryPendingUserMessage();
  }, [retryPendingUserMessage]);

  const handleDeleteMessage = useCallback(async (messageId: string) => {
    const msg = messagesDataRef.current.find((m) => m.id === messageId);
    if (!msg || msg.dbId === undefined) return;

    try {
      await deleteMessage(msg.dbId);
      setMessages((prev) => prev.filter((m) => m.id !== messageId));
    } catch (err) {
      setError(t("app.deleteFailed", { error: String(err) }));
    }
  }, [t]);

  const handleForkMessage = useCallback(async (messageId: string) => {
    // One snapshot for the whole handler: the transcript is replaced per
    // streamed token, and a fork must cut at the row the user clicked, not at
    // whatever arrived between the click and the reload.
    const transcript = messagesDataRef.current;
    const msg = transcript.find((m) => m.id === messageId);
    if (!msg || msg.dbId === undefined) return;

    const newSessionId = crypto.randomUUID();
    try {
      await forkSession(sessionId, newSessionId, msg.dbId);
      // Reload history panel will pick up the new session on next open
      // Switch to the new session
      const forkedMessages = transcript
        .filter((m) => m.dbId !== undefined && m.dbId <= msg.dbId!)
        .map((m) => ({ ...m, id: crypto.randomUUID() }));
      followBottomRef.current = true;
      setMessages(forkedMessages);
      setSessionId(newSessionId);
      // The fork inherits the role snapshot from the database, but the
      // composer's pending selection belongs to the old conversation.
      resetEmbeddedAgents();
      setPendingRetryMessageId(null);
      setError(null);
    } catch (err) {
      setError(t("app.forkFailed", { error: String(err) }));
    }
  }, [sessionId, resetEmbeddedAgents, t]);

  /**
   * Push the composed text into the turn that is already running.
   *
   * While a turn runs the composer is an injection channel, not a new-message
   * channel: the text joins that turn at its next request boundary. Enter and
   * the primary button are the same gesture here, so both call this. A session
   * whose turn runs in a background driver owns its own stream and takes the
   * text directly, without going through the backend's injection boundary.
   */
  function appendComposer() {
    // A built-in command wins over an injection too: `/plan` while a turn
    // runs toggles the mode for the next turn instead of travelling as text.
    const command = builtinSlashCommandOf(input);
    if (command) {
      setInput("");
      runBuiltinSlashCommand(command.name);
      return;
    }
    if (streaming) {
      void appendInjection();
      return;
    }
    if (driverVisible && visibleDriver) {
      const text = input.trim();
      if (!text) return;
      setInput("");
      void visibleDriver.inject(text);
    }
  }

  function handleKeyDown(e: React.KeyboardEvent) {
    if (backupExporting) {
      e.preventDefault();
      return;
    }

    // An IME composition (pinyin, kana, …) owns Enter/Tab and the arrows until
    // it commits. Acting on those keys would accept a mention row or send the
    // message mid-composition — and embedded role tokens are usually CJK, so
    // the popup is often open while an IME is active.
    if (e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229) return;

    // An open composer popup (`@file`, `/` capabilities or `#` folder) owns
    // the arrow keys, Enter/Tab and Escape while it is visible. Their token
    // grammars are mutually exclusive (no trigger character can appear inside
    // another token), so at most one is open and it decides which list, index
    // and accept handler the keys act on. One table instead of a branch per
    // popup, so a further trigger cannot forget a key.
    const popups = [
      {
        open: mentionState.open,
        count: mentionItems.length,
        move: (delta: number) =>
          setMentionIndex((prev) => wrapIndex(prev + delta, mentionItems.length)),
        accept: () => {
          const item = mentionItems[mentionActiveIndex];
          if (item) acceptMention(item);
        },
      },
      {
        open: slashState.open,
        count: slashItems.length,
        move: (delta: number) =>
          setSlashIndex((prev) => wrapIndex(prev + delta, slashItems.length)),
        accept: () => {
          const item = slashItems[slashActiveIndex];
          if (item) acceptSlash(item);
        },
      },
      {
        open: subWorkspaceState.open,
        count: subWorkspaceItems.length,
        move: (delta: number) =>
          setSubWorkspaceIndex((prev) =>
            wrapIndex(prev + delta, subWorkspaceItems.length),
          ),
        accept: () => {
          const item = subWorkspaceItems[subWorkspaceActiveIndex];
          if (item) acceptSubWorkspace(item);
        },
      },
    ];
    const popup = popups.find((candidate) => candidate.open);
    if (popup) {
      if (e.key === "Escape") {
        e.preventDefault();
        closeMention();
        closeSlash();
        closeSubWorkspace();
        return;
      }
      if (popup.count > 0) {
        if (e.key === "ArrowDown" || e.key === "ArrowUp") {
          e.preventDefault();
          popup.move(e.key === "ArrowDown" ? 1 : -1);
          return;
        }
        if (e.key === "Enter" || e.key === "Tab") {
          e.preventDefault();
          popup.accept();
          return;
        }
      }
    }

    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      // While a turn is running the composer is an injection channel, not a
      // new-message channel: the text joins the running turn at its next
      // request boundary instead of starting a second turn. The same holds
      // for a session whose turn runs in a background driver.
      if (streaming || (driverVisible && visibleDriver)) {
        appendComposer();
      } else {
        sendMessage();
      }
    }
  }

  /**
   * Pick the model for the visible conversation. The choice is also that
   * conversation's memory of it: `sessionSettingsRef` is what a later switch
   * back restores (a new chat inherits it through `selectedModel` itself).
   */
  const handleModelChange = useCallback(
    (model: string) => {
      setSelectedModel(model);
      sessionSettingsRef.current.set(sessionId, {
        model,
        effort: reasoningEfforts[model] ?? "",
      });
    },
    [sessionId, reasoningEfforts]
  );

  /**
   * Store the thinking depth of the selected model and persist it right away:
   * it is a per-model preference that must apply to the very next request, so
   * it must not wait for "Save Changes" in Settings.
   *
   * The config is re-read before writing because the skills / tools panels own
   * other parts of it and must not be rolled back by this change.
   */
  const handleReasoningEffortChange = useCallback(
    async (effort: string) => {
      setReasoningEfforts((prev) => {
        const next = { ...prev };
        if (effort) next[selectedModel] = effort;
        else delete next[selectedModel];
        return next;
      });
      // This conversation's own depth for this model: a switch back restores
      // the pair together (see `turnSettings.ts`).
      sessionSettingsRef.current.set(sessionId, { model: selectedModel, effort });

      try {
        const cfg = await getConfig();
        const next = { ...(cfg.model_reasoning_effort ?? {}) };
        if (effort) next[selectedModel] = effort;
        else delete next[selectedModel];
        await saveConfig({ ...cfg, model_reasoning_effort: next });
      } catch (err) {
        console.error("Failed to persist the reasoning effort", err);
      }
    },
    [selectedModel, sessionId],
  );

  /**
   * Open one tool call in the right-hand inspector dock. Mirrors
   * `toggleSidebar`: clicking the row the panel already shows closes it.
   */
  const handleInspectToolCall = useCallback((messageId: string, entry: ToolCallEntry) => {
    setInspector((prev) => {
      // A digest stub has no id yet: clicking one opens the panel but never
      // toggles it closed, because two stubs would share the empty id.
      const same =
        prev !== null &&
        prev.messageId === messageId &&
        prev.callId === entry.task_id &&
        entry.task_id !== "";
      return same ? null : { callId: entry.task_id, messageId, snapshot: entry };
    });
  }, []);

  const closeInspector = useCallback(() => setInspector(null), []);

  /** Commit a width dragged (or nudged) on the dock's left edge. */
  const handleInspectorResize = useCallback((pct: number) => {
    const next = clampInspectorWidth(pct);
    setInspectorWidth(next);
    saveInspectorWidth(next);
  }, []);

  /**
   * One stable `onInspect` per message, cached by id.
   *
   * The callbacks reach a memoised tool card: handing the card a fresh closure
   * per render would re-render every card on every streamed token. `ChatMessage`
   * binds its own the same way; this is for the `tool_group` rows the
   * transcript draws directly.
   */
  const inspectCallbacksRef = useRef(new Map<string, (entry: ToolCallEntry) => void>());
  const inspectFor = useCallback(
    (messageId: string) => {
      let callback = inspectCallbacksRef.current.get(messageId);
      if (!callback) {
        callback = (entry: ToolCallEntry) => handleInspectToolCall(messageId, entry);
        inspectCallbacksRef.current.set(messageId, callback);
      }
      return callback;
    },
    [handleInspectToolCall],
  );

  function toggleSidebar(panel: Sidebar) {
    // Clicking the open panel's button closes it.
    if (sidebar === panel) {
      closeSidebar();
      return;
    }

    // Switching to another panel while the sidebar is already visible swaps the
    // shell in place: replaying the entrance on every tab click would flash a
    // 400px frosted surface.
    setSidebar(panel);
  }

  function closeSidebar() {
    // `AnimatePresence` owns the exit spring and unmounts the aside when it
    // settles; the state drops to null at once, so the rest of the app (title,
    // Escape, chat clicks) sees a closed sidebar immediately.
    if (!sidebar) return;
    setSidebar(null);
  }

  function handleChatAreaClick(event: React.MouseEvent<HTMLDivElement>) {
    if (!sidebar) return;
    if ((event.target as HTMLElement).closest('.toolbar')) return;
    closeSidebar();
  }

  async function clearChat() {
    // Multi-session: opening a new chat keeps a running reply alive — the
    // turn is handed to its background driver instead of being stopped, and
    // the badge in History shows it until it settles.
    if (streaming) {
      const handed = await handoffForegroundTurn();
      if (!handed) return;
    }
    resetConversation();
  }
  /**
   * Start a fresh conversation addressed to one sub-agent: the `/` capability
   * picker's `agent` row, minus the typing. The `+token` is seeded in the new
   * session's draft and the agent rides in `embeddedAgents`, so the first send
   * freezes the role snapshot exactly like a picked agent would.
   */
  async function handleChatWithAgent(mention: AgentMentionOption) {
    const beforeId = sessionIdRef.current;
    await clearChat();
    // Handoff can be refused (no turn id); the user was already told why and
    // the current conversation stays as it is.
    if (sessionIdRef.current === beforeId) return;
    const text = `+${mention.token} `;
    setInput(text);
    setEmbeddedAgents([mention]);
    closeSidebar();
    requestAnimationFrame(() => {
      const el = textareaRef.current;
      el?.focus();
      el?.setSelectionRange(text.length, text.length);
    });
  }
  /** Re-read the roster's emoji map for the transcript cards' avatars. */
  function refreshAgentEmojis() {
    listSubAgents()
      .then((agents) => setAgentEmojis(agentEmojiByName(agents)))
      .catch(console.error);
  }
  /**
   * Open the agents side panel on one sub-agent task's conversation — the
   * transcript card's "对话" action. Functional setters only, so the handler's
   * identity is stable: `ChatMessage` is memoised and a fresh closure per render
   * would re-render every card on every streamed token.
   */
  const handleOpenAgentChat = useCallback((taskId: string) => {
    if (!taskId) return;
    setSidebar((prev) => (prev === "agents" ? prev : "agents"));
    setAgentFocus((prev) => ({ taskId, seq: (prev?.seq ?? 0) + 1 }));
  }, []);
  /**
   * Open the agents side panel on a sub-agent task's meeting room — the
   * transcript card's "会议室" action. Stable identity, like the chat handler:
   * `ChatMessage` is memoised and a fresh closure per render would re-render
   * every card on every streamed token.
   */
  const handleOpenAgentRoom = useCallback((taskId: string, busId: string) => {
    if (!busId) return;
    setSidebar((prev) => (prev === "agents" ? prev : "agents"));
    setAgentRoom((prev) => ({ taskId, busId, seq: (prev?.seq ?? 0) + 1 }));
  }, []);
  async function handleStartVoice() {
    if (voiceMode || voiceStartingRef.current || !voiceInputEnabled) return;
    voiceStartingRef.current = true;
    try {
      closeSidebar();
      // Default to the current session; only the empty home screen starts a new one.
      if (shouldCreateNewSessionForVoice(messages.length)) {
        const beforeId = sessionIdRef.current;
        await clearChat();
        // Handoff can be refused; only enter voice mode on a real fresh session.
        if (sessionIdRef.current === beforeId) return;
      }
      setVoiceMode(true);
    } finally {
      voiceStartingRef.current = false;
    }
  }
  // Latest `clearChat` for the mount-once `tray-new-chat` listener.
  newChatRef.current = clearChat;

  // ── Multi-session: visible-session gating ────────────────────────────────
  // The composer serves whichever conversation is visible. A session whose
  // turn runs in a background driver keeps its injection channel (Enter) and
  // its Stop button; both route through the driver instead of the foreground
  // machinery. `driversVersion` is what re-renders this on ownership changes.
  const visibleDriver = driversRef.current.get(sessionId);
  const driverVisible = !!visibleDriver && !visibleDriver.isSettled();
  const composerBusy = streaming || driverVisible;
  /**
   * The primary button's third state. A busy turn plus text in the box means
   * "add it to the turn that is running" — the same thing Enter does — so the
   * button must say so instead of offering to stop a turn the text is meant to
   * join. Without text it stays the stop button.
   */
  const canAppend = composerBusy && !backupExporting && !!input.trim();
  /**
   * Settings → Advanced → Pin model. Once the conversation has a reply its model
   * is frozen, so the picker greys out instead of offering a switch the provider
   * prefix cache cannot absorb (the new model would re-read the whole transcript
   * cold). A conversation with no reply is still free to choose — that pick is
   * exactly what gets frozen, and `chat_completion` repeats the rule in the
   * backend so a retry or an old client cannot get around it.
   */
  const modelPinned = pinModel && messages.some((m) => m.role === "assistant");

  // ── The Stop button's two endings ────────────────────────────────────────
  // Stop asks before it throws a turn away: end it now, or let it write down
  // where the work stands (plan / done / not done) and end itself. The set
  // remembers which conversations already asked for the second one, so the
  // button says "summarizing" instead of offering the same choice again — and a
  // conversation switched away from and back keeps saying it.
  const [stopConfirmOpen, setStopConfirmOpen] = useState(false);
  const [summaryStopSessions, setSummaryStopSessions] = useState<
    ReadonlySet<string>
  >(() => new Set());
  const stopSummaryRequested = summaryStopSessions.has(sessionId);
  // The mark only means "this turn is wrapping up": the moment the turn stops
  // running — the summary arrived, an error, or a hard Stop — it is spent, and
  // so is the popover that asked.
  useEffect(() => {
    if (composerBusy) return;
    setStopConfirmOpen(false);
    setSummaryStopSessions((current) => {
      if (!current.has(sessionId)) return current;
      const next = new Set(current);
      next.delete(sessionId);
      return next;
    });
  }, [composerBusy, sessionId]);

  // ── The turn gate: one blocking surface, routed per conversation ─────────
  // A pending ask belongs to the conversation whose turn it blocks, so only
  // that conversation's window renders it. Everywhere else it is a History
  // badge plus one notification, and switching to that conversation shows the
  // card immediately — the record is already in state, nothing is re-fetched
  // or re-announced. Approval wins over the question form when both are
  // somehow pending (the risk came first, so it is answered first).
  const gateKind: "confirm" | "ask" | null = pendingConfirm
    ? "confirm"
    : pendingAsk
      ? "ask"
      : null;

  /** Sessions waiting on the user: History badges + the toolbar's hint dot. */
  const waitingSessions = useMemo(() => {
    const waiting: Record<string, "confirm" | "ask"> = {};
    for (const sid of Object.keys(pendingConfirms)) waiting[sid] = "confirm";
    for (const sid of Object.keys(pendingAsks)) {
      if (!waiting[sid]) waiting[sid] = "ask";
    }
    return waiting;
  }, [pendingConfirms, pendingAsks]);

  /** The visible text a pending question form is asking *about*. The gate's
   *  scrim hides the transcript, so the card repeats the tail of the assistant
   *  message that owns the blocked call: `call_id` is that call's
   *  `tool_call.id`, which the tool row carries as `task_id`, so a turn that
   *  asks twice shows each form its own round. Only the message text — never
   *  the reasoning, which the questions are not about. No owner — a
   *  sub-agent's call, or a reload whose partial row was never persisted —
   *  means no block at all: another message's text would be worse than none.
   *  Guarded on `gateKind` so a plain streaming turn never scans `messages`
   *  for this. */
  const askContext = useMemo(() => {
    if (gateKind !== "ask" || !pendingAsk) return "";
    const callId = pendingAsk.call_id;
    if (!callId) return "";
    const content = messages.find((m) =>
      m.tool_calls?.some((call) => call.task_id === callId),
    )?.content;
    if (content === undefined) return "";
    const text =
      typeof content === "string"
        ? content
        : content.map((part) => (part.type === "text" ? part.text : "")).join("");
    return text.trim();
  }, [gateKind, pendingAsk, messages]);

  /** Waiting conversations the user is not looking at — the count the History
   *  button advertises while the sidebar is closed. */
  const waitingElsewhere = Object.keys(waitingSessions).filter(
    (id) => id !== sessionId,
  ).length;
  /** Conversations with a turn in flight right now, the current one included —
   *  the count the History button shows beside its label. */
  const runningSessionCount = Object.keys(runningSessions).length;

  /**
   * The Stop button's second option: end this turn at its next request boundary
   * with a progress summary instead of tearing it down.
   *
   * The turn keeps running (the summary is its last request, tools switched
   * off), so nothing is settled here — the ordinary `chat-done` closes it. When
   * the backend answers `false` there is no turn left to summarize, so this
   * falls back to the plain Stop rather than leaving a composer that waits for
   * an answer that can never arrive.
   */
  async function stopWithSummary() {
    setStopConfirmOpen(false);
    const accepted = await requestTurnStopSummary(sessionId).catch(() => false);
    if (!accepted) {
      stopNow();
      return;
    }
    setSummaryStopSessions((current) => {
      const next = new Set(current);
      next.add(sessionId);
      return next;
    });
  }

  /**
   * The Stop button's first option — the whole of what the click used to do:
   * tear the turn down now.
   */
  function stopNow() {
    setStopConfirmOpen(false);
    if (streaming) {
      void stopStreaming();
      return;
    }
    if (visibleDriver && !visibleDriver.isSettled()) {
      // Same rule as the foreground Stop: the driver settles on the click, and
      // the sweep must not restore the badge.
      markTurnStopped(sessionId, visibleDriver.turnId);
      void visibleDriver.stop();
    }
  }

  async function stopStreaming() {
    // The turn this click ends, read before the invoke: the registry may forget
    // it while the answer is on its way.
    const stoppingTurnId =
      runningSessions[sessionId]?.turn_id ?? currentTurnIdRef.current;
    try {
      await stopChatCompletion(sessionId);
    } catch (err) {
      setError(String(err));
    }
    // Stop is terminal for this window whatever the backend is still doing with
    // the turn: a cancel only takes effect at the turn's next loop boundary, and
    // the boundary it can be sitting in (a provider response to a large request,
    // a foreground tool) is minutes wide. The badge and its running clock must
    // not count through that, so the entry goes now — and the mark keeps the
    // reconcile sweep from handing it back until the backend agrees.
    markTurnStopped(sessionId, stoppingTurnId);
    dropRunningSession(sessionId);

    if (cleanupRef.current) {
      cleanupRef.current();
      cleanupRef.current = null;
    }

    // Stop is a terminal event for the turn: close its statistics so the
    // partial row still shows how long it ran and what it spent.
    const turnUsage = settleTurnStats();

    // A step that was still running when the user hit Stop never completed:
    // settle it so the group does not keep a spinner spinning forever.
    const assistantId = currentAssistantMessageIdRef.current;
    const activeMessage = assistantId
      ? messages.find((m) => m.id === assistantId)
      : undefined;
    const stopSuffix = "\n\n" + t("app.generationStopped");
    // A stopped turn ends whatever gate it was holding: the backend answers a
    // pending approval as "not confirmed" and a pending question as
    // "cancelled", so drop this conversation's card here too. A gate that
    // belongs to another conversation is left alone.
    setPendingConfirms((current) => putGate(current, sessionId, null));
    setPendingAsks((current) => putGate(current, sessionId, null));
    // A stopped turn cancels what it was doing — it is not a failure, and the
    // row must not keep spinning: `cancelled` says the user ended it, and a
    // step that never started stays `skipped` (see `settleInFlight`).
    const settledToolCalls = currentToolCallsRef.current.map((e) =>
      settleInFlight(e, "cancelled"),
    );
    // The turn is over: sub-agents were torn down by the backend and their
    // `agent-task-done` events arrive after the listeners are gone, so settle
    // the per-agent spinners and drop the in-turn progress rows here.
    setAgentStatuses({});
    hasRunningToolCallRef.current = false;
    currentAssistantMessageIdRef.current = null;
    currentToolCallsRef.current = [];
    pendingAgentTokensRef.current.clear();
    setMessages((prev) =>
      prev
        .filter((m) => !m.id.startsWith("agent-progress-"))
        .map((m) => {
          if (!m.streaming) return m;
          // `content` may be a string OR a multimodal array — only mutate
          // string content (assistant streamed text). Leave other shapes
          // untouched.
          if (typeof m.content !== "string") {
            return {
              ...m,
              streaming: false,
              ...(m.id === assistantId
                ? {
                    status: "stopped" as const,
                    ...(turnUsage ? { usage_meta: turnUsage } : {}),
                  }
                : {}),
            };
          }
          const content = isGenerationStopped(m.content)
            ? m.content
            : (m.content || "") + stopSuffix;
          return {
            ...m,
            content,
            streaming: false,
            ...(m.id === assistantId
              ? {
                  status: "stopped" as const,
                  ...(settledToolCalls.length ? { tool_calls: settledToolCalls } : {}),
                  ...(turnUsage ? { usage_meta: turnUsage } : {}),
                }
              : {}),
          };
        })
    );
    // Keep the partial stopped reply on disk; the stop marker is UI-only and
    // gets stripped from the model context when the turn is replayed.
    if (assistantId && activeMessage) {
      const rawContent = typeof activeMessage.content === "string" ? activeMessage.content : "";
      const savedContent = rawContent
        ? (isGenerationStopped(rawContent) ? rawContent : rawContent + stopSuffix)
        : "";
      const deliveredInjections = currentInjectionsRef.current;
      if (savedContent.trim() || activeMessage.reasoning_content?.trim() || settledToolCalls.length > 0) {
        saveHistory(
          sessionId,
          "assistant",
          savedContent,
          settledToolCalls.length > 0 ? JSON.stringify(settledToolCalls) : undefined,
          activeMessage.reasoning_content || undefined,
          undefined,
          deliveredInjections.length > 0 ? JSON.stringify(deliveredInjections) : undefined,
          undefined,
          "stopped",
          turnUsage,
          currentTurnIdRef.current ?? undefined,
        )
          .then((dbId) => {
            setMessages((prev) =>
              prev.map((m) => (m.id === assistantId ? { ...m, dbId } : m))
            );
          })
          .catch(console.error);
      }
    }
    // The stop ends the turn: the deliveries recorded so far are saved above,
    // so the ref must not leak them into a later turn, and whatever never
    // reached a request is re-sent as the next user turn — the same rule
    // `onDone` / `onError` apply. (The backend dropped its own copy when the
    // turn's injection window closed.)
    currentInjectionsRef.current = [];
    flushUndeliveredInjections(sessionId);
    streamingRef.current = false;
    setStreaming(false);
  }

  /** Keep the Export-PDF gate in step with what the editor holds. */
  const handleMarkdownEditorEdit = useCallback(() => {
    setMarkdownHasContent(Boolean(markdownEditorRef.current?.getMarkdown().trim()));
  }, []);

  async function handleSaveMarkdownEditor() {
    if (!markdownPath.trim()) {
      setError(t("app.markdownPathEmpty"));
      return;
    }

    setMarkdownSaving(true);
    try {
      await saveMarkdownFile(
        markdownPath,
        markdownEditorRef.current?.getMarkdown() ?? markdownDraft,
      );
      setMarkdownEditorOpen(false);
    } catch (err) {
      setError(t("app.markdownSaveFailed", { error: String(err) }));
    } finally {
      setMarkdownSaving(false);
    }
  }

  /**
   * Write the draft's preview to a PDF file.
   *
   * The editor document is cloned instead of the markdown being rendered again:
   * what leaves the app is exactly what the editor shows. Building a
  * self-contained document (KaTeX inlined, system fonts) is what lets another
  * process print it; `exportHtmlAsPdf` owns the save dialog and the fallback.
   */
  async function handleExportMarkdownPdf() {
    if (!markdownHasContent || markdownPdfBusy) return;
    const suggested = markdownPath.trim()
      ? `${markdownPath.replace(/\.[^./\\]+$/, "")}.pdf`
      : "markdown.pdf";
    setMarkdownPdfBusy(true);
    try {
      // `printDocument` (the print shell + the inlined KaTeX stylesheet and
      // its font URLs) is only needed when a PDF is actually written, so it is
      // not part of the boot bundle.
      const { MARKDOWN_PRINT_CSS } = await import("./utils/printDocument");
      const result = await exportHtmlAsPdf({
        title: suggested.replace(/^.*[\\/]/, ""),
        bodyHtml: markdownEditorRef.current?.getHtml() ?? "",
        extraCss: MARKDOWN_PRINT_CSS,
        defaultPath: suggested,
      });
      if (result === "printed") setError(t("app.pdfFallback"), "warning");
    } catch (err) {
      setError(t("app.pdfFailed", { error: String(err) }));
    } finally {
      setMarkdownPdfBusy(false);
    }
  }

  /**
   * The depth the visible turn was frozen with. A turn cannot be
   * re-parameterised, and the per-model config may have moved since it began,
   * so while one runs its own value is what the control must show.
   */
  const liveEffort = composerBusy ? runningSessions[sessionId]?.effort : undefined;
  /** The thinking-depth control only makes sense for reasoning-capable models. */
  // `minimal` and `xhigh` remain valid in stored configuration but are no
  // longer offered by the control: show the level they map onto.
  const reasoningEffort = (() => {
    const stored = liveEffort ?? reasoningEfforts[selectedModel] ?? "";
    if (stored === "minimal") return "low";
    if (stored === "xhigh") return "max";
    return stored;
  })();
  // What the current model can actually be asked for: one flag per depth the
  // catalogue lists for it (see `reasoningDepthSupport`). Only the rows it
  // offers are shown — a stored value the model does not list still reaches
  // the request path (the backend resolves it to the nearest listed depth),
  // it just is not offered as a choice here.
  const depthSupport = reasoningDepthSupport(selectedMetadata);
  // Shown for catalogue-matched reasoning models, and kept for any model that
  // already has a depth configured (e.g. an unmatched model set by hand).
  const reasoningSupported = selectedMetadata?.supports_reasoning === true || reasoningEffort !== "";
  /** The rows the control lists: Default plus every depth this model offers. */
  const reasoningOptions = useMemo(
    () =>
      [
        { value: "", label: t("app.reasoningDefault") },
        { value: "off", label: t("app.reasoningOff"), shown: depthSupport.off },
        { value: "low", label: t("app.reasoningLow"), shown: depthSupport.low },
        { value: "medium", label: t("app.reasoningMedium"), shown: depthSupport.medium },
        { value: "high", label: t("app.reasoningHigh"), shown: depthSupport.high },
        { value: "max", label: t("app.reasoningMax"), shown: depthSupport.max },
      ]
        .filter((row) => row.shown !== false)
        .map(({ shown: _shown, ...row }) => row),
    [t, depthSupport.off, depthSupport.low, depthSupport.medium, depthSupport.high, depthSupport.max],
  );
  /**
   * What the trigger displays. A stored depth the model does not list (the
   * config was written for another model, or the catalogue moved since) has
   * no row to select, so the trigger falls back to Default — the request
   * still carries the stored value and the backend resolves it.
   */
  const reasoningDisplay = reasoningOptions.some((row) => row.value === reasoningEffort)
    ? reasoningEffort
    : "";

  // ─── Composer `@file` mentions ────────────────────────────────────────────

  /**
   * Files the `@file` popup offers: every workspace file whose path fits one
   * token, ranked by file name first and path second.
   *
   * Not filtered by the model's capabilities any more — a file it cannot read is
   * still mentionable, and the send step hands the assistant the path instead of
   * the bytes (the popup marks that per row). A path that cannot be written as
   * a single token is still hidden, because the token would resolve elsewhere.
   */
  const mentionItems = useMemo(() => {
    if (!mentionState.open || !workspaceFiles) return [];
    const scored: { item: WorkspaceFileEntry; score: number }[] = [];
    for (const file of workspaceFiles) {
      if (!isMentionExpressible(file.path)) continue;
      const score = scoreWorkspaceFile(file, mentionState.query);
      if (score === null) continue;
      scored.push({ item: file, score });
    }
    scored.sort(
      (a, b) =>
        a.score - b.score ||
        a.item.path.length - b.item.path.length ||
        a.item.path.localeCompare(b.item.path),
    );
    return scored.slice(0, MENTION_MAX_ITEMS).map((entry) => entry.item);
    // No `selectedMetadata` here: the list no longer depends on the model —
    // what it can actually take is decided per row (and per send).
  }, [mentionState.open, mentionState.query, workspaceFiles]);

  /** Index stays valid while the filtered list shrinks under the cursor. */
  const mentionActiveIndex = Math.min(mentionIndex, Math.max(0, mentionItems.length - 1));

  const closeMention = fileMention.close;
  const syncMentionFromInput = fileMention.sync;

  /**
   * Insert `@<path>` for `item` and leave the caret right behind it, so a
   * `#12-24` range can be typed straight away.
   */
  const acceptMention = useCallback(
    (item: WorkspaceFileEntry) => {
      const el = textareaRef.current;
      const caret = el?.selectionStart ?? input.length;
      const token = `@${item.path}`;
      const before = input.slice(0, mentionState.start);
      const after = input.slice(Math.max(caret, mentionState.start));
      setInput(`${before}${token}${after}`);
      closeMention();
      requestAnimationFrame(() => {
        const position = before.length + token.length;
        el?.focus();
        el?.setSelectionRange(position, position);
      });
    },
    [closeMention, input, mentionState.start],
  );

  // ─── Composer `/` capability picker ───────────────────────────────────────

  /**
   * Whether a sub-agent may still be embedded: a `+token` only travels with a
   * conversation that has no message yet (the backend snapshots the role on
   * the first send), and not while a reply streams or a backup runs.
   */
  const agentsEmbeddable = !streaming && !backupExporting && messages.length === 0;

  /**
   * The `/` picker's rows, ranked and labelled by `capabilityOptions`:
   * built-in commands (`tool`), skills (`skill`) and — while the conversation
   * can still embed a role — sub-agents (`agent`).
   */
  const slashItems = useMemo(() => {
    if (!slashState.open) return [];
    return capabilityOptions(
      {
        query: slashState.query,
        skills: capabilityCatalog?.skills ?? [],
        agents: agentsEmbeddable ? capabilityCatalog?.agents ?? [] : [],
        isSkillEnabled: (name) => skillStatus?.skills[name]?.enabled === true,
        t,
      },
      MENTION_MAX_ITEMS,
    );
  }, [
    slashState.open,
    slashState.query,
    capabilityCatalog,
    agentsEmbeddable,
    skillStatus,
    t,
  ]);

  /** Index stays valid while the filtered list shrinks under the cursor. */
  const slashActiveIndex = Math.min(slashIndex, Math.max(0, slashItems.length - 1));

  const closeSlash = capabilityMention.close;
  const syncSlashFromInput = capabilityMention.sync;

  /**
   * Accept a `/` row, replacing the `/query` that opened the popup (the whole
   * token, wherever the caret sits in it):
   *
   * - `tool` runs at once — the command's token leaves the draft and never
   *   travels as text;
   * - `agent` writes `+<token>` at the draft's head, the only anchor that
   *   embeds a role, and records the agent in `embeddedAgents`;
   * - `skill` leaves `/<name>` in the body as the reference the model resolves
   *   with `use_skill`.
   */
  const acceptSlash = useCallback(
    (item: CapabilityOption) => {
      const el = textareaRef.current;
      const start = slashState.start;
      let end = start + 1;
      while (end < input.length && !/[\s/@#]/.test(input[end])) end += 1;
      const before = input.slice(0, start);
      const after = input.slice(end);
      if (item.kind === "tool") {
        setInput(`${before}${after}`);
        closeSlash();
        runBuiltinSlashCommand(item.name);
        requestAnimationFrame(() => {
          el?.focus();
          el?.setSelectionRange(before.length, before.length);
        });
        return;
      }
      if (item.kind === "agent" && item.agent) {
        const agent = item.agent;
        const placed = placeAgentToken(`${before}${after}`, before.length, agent.token);
        setInput(placed.text);
        setEmbeddedAgents((prev) =>
          prev.some((existing) => existing.id === agent.id) ? prev : [...prev, agent],
        );
        closeSlash();
        requestAnimationFrame(() => {
          el?.focus();
          el?.setSelectionRange(placed.caret, placed.caret);
        });
        return;
      }
      const token = `/${item.name}`;
      setInput(`${before}${token}${after}`);
      closeSlash();
      requestAnimationFrame(() => {
        const position = before.length + token.length;
        el?.focus();
        el?.setSelectionRange(position, position);
      });
    },
    [closeSlash, input, slashState.start, runBuiltinSlashCommand],
  );

  /**
   * Skill names known in this workspace. A sent `/name` token is only
   * highlighted when it names a real skill, so ordinary text such as
   * `/usr/bin` stays plain.
   */
  const knownSkillNames = useMemo(() => {
    const names = new Set<string>();
    for (const option of capabilityCatalog?.skills ?? []) names.add(option.name);
    for (const name of Object.keys(skillStatus?.skills ?? {})) names.add(name);
    // A built-in slash command shadows a skill of the same name — the name is
    // never collected as a skill token.
    return Array.from(names)
      .filter((name) => !isBuiltinCommandName(name))
      .sort();
  }, [capabilityCatalog, skillStatus]);

  /**
   * The `/skill` names each user message invoked, so its bubble can hide them.
   * Read once per transcript commit — parsing every body on every render would
   * walk the whole conversation on each streamed token.
   *
   * The list is cached on the message object: a streamed token replaces only
   * the assistant row (`prev.map` returns every other row untouched), so the
   * cached arrays keep their references and `memo(ChatMessage)` keeps skipping
   * the user rows. Without the cache every token handed each user bubble a
   * fresh array and re-rendered all of them.
   */
  const turnSkillsCache = useMemo(
    () => new WeakMap<Message, string[]>(),
    [knownSkillNames],
  );
  const turnSkillsByMessage = useMemo(() => {
    const skills = new Map<string, string[]>();
    for (const m of messages) {
      if (m.role !== "user") continue;
      let tokens = turnSkillsCache.get(m);
      if (!tokens) {
        tokens = skillTokensIn(contentToText(m.content), knownSkillNames);
        turnSkillsCache.set(m, tokens);
      }
      skills.set(m.id, tokens);
    }
    return skills;
  }, [messages, knownSkillNames, turnSkillsCache]);

  /**
   * What the composer's status bar states: the `#` folder this conversation
   * works in, the `+agent` roles and the `/skill` names the draft invokes, in
   * the pickers' own glyphs. `composerStatus.ts` reads the same rules the send
   * path does, so the bar never promises a choice the turn would not carry;
   * the frozen values take over as soon as the first send clears the draft, so
   * the bar never blinks empty between a send and the next draft.
   */
  // Only the boolean matters to the status bar: a streamed token changes
  // `messages` on every commit, and depending on the array itself rebuilt the
  // whole context object each time.
  const hasReply = useMemo(
    () => messages.some((m) => m.role === "assistant"),
    [messages],
  );

  const composerContext = useMemo(
    () =>
      composerContextValues({
        draft: input,
        pinnedSubWorkspace,
        embeddedAgents,
        sessionRoles,
        hasReply,
        knownSkills: knownSkillNames,
      }),
    [input, pinnedSubWorkspace, embeddedAgents, sessionRoles, hasReply, knownSkillNames],
  );

  // ─── Composer `#` sub-workspace ───────────────────────────────────────────

  /**
   * Folders the `#` popup offers, best first — the direct children of the
   * typed prefix. When the query names a folder that does not exist yet, one
   * extra row offers to create it (`create: true`).
   */
  const subWorkspaceItems = useMemo(() => {
    if (!subWorkspaceState.open) return [];
    const query = subWorkspaceState.query;
    const known = subWorkspaceOptions ?? [];
    const rows = rankSubWorkspaceOptions(known, query, MENTION_MAX_ITEMS);
    const path = query.replace(/\/+$/, "");
    if (
      isSubWorkspaceQueryValid(query) &&
      !known.some((option) => option.path === path) &&
      rows.length < MENTION_MAX_ITEMS
    ) {
      rows.push({
        path,
        name: path.slice(path.lastIndexOf("/") + 1),
        create: true,
      });
    }
    return rows;
  }, [subWorkspaceState.open, subWorkspaceState.query, subWorkspaceOptions]);

  /** Index stays valid while the filtered list shrinks under the cursor. */
  const subWorkspaceActiveIndex = Math.min(
    subWorkspaceIndex,
    Math.max(0, subWorkspaceItems.length - 1),
  );

  const closeSubWorkspace = subWorkspace.close;
  const syncSubWorkspaceFromInput = subWorkspace.sync;

  /**
   * Insert `#<path>` for `item`, creating the folder first when the row was
   * the "new folder" one. A conversation has one sub-workspace, so an older
   * `#token` elsewhere in the draft is dropped.
   */
  const acceptSubWorkspace = useCallback(
    (item: SubWorkspaceOption) => {
      const el = textareaRef.current;
      const start = subWorkspaceState.start;
      void (async () => {
        let path = item.path;
        if (item.create) {
          try {
            path = await createWorkspaceFolder(item.path);
          } catch (err) {
            setError(
              t("app.subWorkspace.createFailed", { path: item.path, error: String(err) }),
            );
            closeSubWorkspace();
            return;
          }
        }
        const token = `#${path}`;
        // The whole `#query` run is replaced, not just the part before the
        // caret — the caret can sit inside the token (a click or an arrow key).
        let end = start + 1;
        while (end < input.length && !/[\s@#]/.test(input[end])) end += 1;
        const before = stripSubWorkspaceTokens(input.slice(0, start));
        const after = stripSubWorkspaceTokens(input.slice(end));
        const suffix = after === "" || /^\s/.test(after) ? "" : " ";
        setInput(`${before}${token}${suffix}${after}`);
        closeSubWorkspace();
        requestAnimationFrame(() => {
          const position = before.length + token.length + suffix.length;
          el?.focus();
          el?.setSelectionRange(position, position);
        });
      })();
    },
    [subWorkspaceState.start, closeSubWorkspace, input, t],
  );

  /**
   * Insert a trigger character at the caret and open the picker it stands for.
   *
   * The composer's second row offers `@`, `/` and `#` as buttons, but they are
   * not a second input path: each writes exactly the character typing would
   * have written and then hands over to the same `sync*` function, so the
   * popup query, the caret reset and the acceptance rules stay in one place.
   * The `/` button opens the one capability picker (`tool` / `skill` /
   * `agent`) — the old `+` button is gone, agents are picked from `/`.
   *
   * `#` is the exception: its grammar accepts only the draft's first
   * character or the spot after the line's `+agent` head, so a caret in prose
   * would write a character that opens nothing.
   * `subWorkspaceTokenInsertion` names the nearest allowed spot instead, and
   * the caret lands right after the character so the query is still typed in
   * place.
   */
  const insertComposerTrigger = useCallback(
    (trigger: "@" | "/" | "#") => {
      const el = textareaRef.current;
      const caret = el?.selectionStart ?? input.length;
      const spot = trigger === "#" ? subWorkspaceTokenInsertion(input, caret) : null;
      const at = spot ? spot.index : caret;
      const written = spot ? spot.fragment : trigger;
      const next = `${input.slice(0, at)}${written}${input.slice(at)}`;
      // The caret sits between the trigger and the space the fragment may carry.
      const position = at + trigger.length;
      setInput(next);
      requestAnimationFrame(() => {
        el?.focus();
        el?.setSelectionRange(position, position);
        if (trigger === "@") syncMentionFromInput(next, position);
        else if (trigger === "/") syncSlashFromInput(next, position);
        else syncSubWorkspaceFromInput(next, position);
      });
    },
    [input, syncMentionFromInput, syncSlashFromInput, syncSubWorkspaceFromInput],
  );

  // ─── Files pasted / dropped onto the composer ─────────────────────────────

  /**
   * Insert `@.data/tmp/…` mentions for files the backend just wrote.
   *
   * A pasted or dropped file has no attachment channel of its own: it becomes a
   * workspace file in `.data/tmp/` and is then referenced like any other
   * mention, so the model sees both the token and the content. Files the
   * selected model cannot consume are inserted the same way — the file stays in
   * the workspace and the send step rewrites its token to the path, which the
   * assistant opens itself — so nothing is dropped silently; the notice below
   * only tells the user that the bytes will not be inlined into the request.
   */
  const insertMentionPaths = useCallback(
    (paths: string[]) => {
      if (paths.length === 0) return;
      const { unsupported } = partitionByModelSupport(paths, selectedMetadata);
      if (unsupported.length > 0) {
        setError(
          t("app.attachmentUnsupported", {
            names: unsupported.map(mentionTokenForPath).join(", "),
            model: selectedModel,
          }),
          "warning",
        );
      }

      // The draft belongs to the conversation on screen *now*, so the key is
      // read from the session ref, never from this callback's closure: a paste
      // resolves after an `await`, and a memoised callback still holding the
      // session it was created for spliced the new mention into the
      // conversation the user had just left — so pasting a screenshot into an
      // empty composer after "新建对话" (or a switch, when the model deps had not
      // changed) dragged the previous conversation's mention back with it.
      const draftSession = sessionIdRef.current;
      const el = textareaRef.current;
      const draft = composerDraftRef.current.get(draftSession) ?? "";
      const caret = el?.selectionStart ?? draft.length;
      const { value, caret: next } = insertMentionTokens(
        draft,
        caret,
        paths.map(mentionTokenForPath),
      );
      // Mirror the new draft immediately: a second paste can land before React
      // commits this one, and it must splice into the text it just produced.
      composerDraftRef.current.set(draftSession, value);
      setInput(value);
      closeMention();
      closeSlash();
      requestAnimationFrame(() => {
        el?.focus();
        el?.setSelectionRange(next, next);
      });
    },
    [closeMention, closeSlash, selectedMetadata, selectedModel, setError, t],
  );

  /**
   * The `@` popup walks the workspace on a 15 s cache; a paste changes what is
   * on disk, so the cache is dropped here.
   */
  const invalidateWorkspaceFileCache = useCallback(() => {
    fileMention.invalidate();
  }, []);

  /**
   * Copy files dropped from the OS into `<workspace>/.data/tmp/` and mention
   * them.
   *
   * Tauri hands the drop over as real paths (the webview never sees the bytes),
   * so this is one IPC round trip per drop.
   */
  const importDroppedPaths = useCallback(
    async (paths: string[]) => {
      if (backupExporting) return;
      if (streaming) {
        setError(t("app.composer.busy"), "warning");
        return;
      }
      try {
        const result = await importWorkspacePaths(paths);
        // A drop can be partly refused (a folder, an oversized file): the files
        // that arrived are attached, the rest is reported.
        if (result.problems.length > 0) {
          setError(result.problems.join("\n"), "warning");
        }
        insertMentionPaths(result.imported);
        if (result.imported.length > 0) invalidateWorkspaceFileCache();
      } catch (err) {
        setError(t("app.composer.dropFailed", { error: String(err) }), "warning");
      }
    },
    [backupExporting, streaming, insertMentionPaths, invalidateWorkspaceFileCache, setError, t],
  );

  /**
   * `Ctrl+V` with files in the clipboard.
   *
   * Only a paste that actually carries files is intercepted — text pasting keeps
   * the browser's own undo history and caret behaviour. Each file is written to
   * `.data/tmp/` and then shows up as an `@.data/tmp/…` mention in the draft.
   */
  const handleComposerPaste = useCallback(
    (event: React.ClipboardEvent<HTMLTextAreaElement>) => {
      const data = event.clipboardData;
      if (!data) return;
      const files = Array.from(data.items)
        .filter((item) => item.kind === "file")
        .map((item) => item.getAsFile())
        .filter((file): file is File => file !== null);
      // A plain text paste is none of our business.
      if (files.length === 0) return;
      event.preventDefault();

      if (backupExporting) return;
      if (streaming) {
        // While a turn runs the composer is an injection channel, and injected
        // text carries no attachments: the file would be saved but never sent.
        setError(t("app.composer.busy"), "warning");
        return;
      }

      void (async () => {
        const { ready, problems } = await preparePastedFiles(files, (kind, name, error) =>
          kind === "tooLarge"
            ? t("app.composer.tooLarge", { name })
            : kind === "empty"
              ? t("app.composer.empty", { name })
              : t("app.composer.unreadable", { name, error: error ?? "" }),
        );
        if (problems.length > 0) setError(problems.join("\n"), "warning");

        const saved: string[] = [];
        const failures: string[] = [];
        for (const item of ready) {
          try {
            saved.push(await savePastedFile(item.name, item.dataUrl));
          } catch (err) {
            failures.push(t("app.composer.saveFailed", { name: item.name, error: String(err) }));
          }
        }
        if (failures.length > 0) setError(failures.join("\n"), "warning");
        insertMentionPaths(saved);
        if (saved.length > 0) invalidateWorkspaceFileCache();
      })();
    },
    [
      backupExporting,
      streaming,
      insertMentionPaths,
      invalidateWorkspaceFileCache,
      setError,
      t,
    ],
  );

  // Native drag-drop. Tauri intercepts HTML5 drops (`dragDropEnabled`), so the
  // only way to learn about a file dragged in from Explorer is this event; it
  // also means the overlay must be driven from here rather than from `dragover`.
  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | null = null;
    getCurrentWebview()
      .onDragDropEvent((event) => {
        const payload = event.payload;
        if (payload.type === "enter" || payload.type === "over") {
          setDropActive(true);
          return;
        }
        setDropActive(false);
        if (payload.type === "leave") return;
        if (payload.paths.length > 0) void importDroppedPaths(payload.paths);
      })
      .then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      })
      .catch((err) => console.error("Failed to watch drag-drop", err));
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [importDroppedPaths]);

  // The session-mirrored panels (the todo list and the plan file) belong to
  // the newest assistant message only (like the background-task group). A
  // turn can end on a tool_group message, so scan backwards for the last
  // assistant message instead of taking the tail.
  const newestAssistantMessageId = useMemo(() => {
    for (let i = messages.length - 1; i >= 0; i -= 1) {
      if (messages[i].role === "assistant") return messages[i].id;
    }
    return null;
  }, [messages]);

  // The plan-file summary handed to the newest assistant message (the step
  // inside its info flow): a stable object, so an unrelated re-render never
  // hands the memoised row a fresh prop for the same plan.
  const planFileSummary = useMemo(
    () =>
      planView
        ? { path: planView.path, revision: planView.revision, lines: planView.lines }
        : undefined,
    [planView],
  );

  // The research report summary handed to the newest assistant message (its
  // document-row button): stable, so an unrelated re-render never hands the
  // memoised row a fresh prop for the same report.
  const researchFileSummary = useMemo(
    () =>
      researchView
        ? {
            path: researchView.path,
            revision: researchView.revision,
            lines: researchView.lines,
          }
        : undefined,
    [researchView],
  );

  const usageTotal = usage ? (usage.total_tokens ?? usage.prompt_tokens + usage.completion_tokens) : 0;
  const fallbackMaxTokens = 131072; // 128k tokens as a hard upper bound for usage ratio calculations when no explicit max is provided
  const usageMax = usage?.max_tokens ?? maxTokens ?? fallbackMaxTokens;
  const usageRatio = usage
    ? (usage.usage_ratio ?? (usageMax > 0 ? usageTotal / usageMax : 0))
    : 0;
  const usagePercent = Math.max(0, Math.min(100, Math.round(usageRatio * 100)));
  // Provider-reported prompt-cache hit of the current request. Absent when the
  // endpoint does not report caching at all (the backend omits the field).
  const usageCachePercent =
    usage?.hit_ratio !== undefined ? Math.round(usage.hit_ratio * 100) : null;
  const usageCacheTooltip =
    usageCachePercent !== null
      ? t("app.contextUsageWithCache", {
          percent: usagePercent,
          cachePercent: usageCachePercent,
        })
      : t("app.contextUsage", { percent: usagePercent });

  /**
   * Unfinished titles of the active list, in list order — and only while that
   * list belongs to the conversation on screen. The fetch resolves a moment
   * after a session switch, and a count from the previous chat must never be
   * shown (or handed to the proactive chain as material) under the new one.
   */
  const resumePending = useMemo(
    () =>
      activeTodo && activeTodo.session_id === sessionId
        ? activeTodo.todos
            .filter((todo) => todo.status === "pending" || todo.status === "in_progress")
            .map((todo) => todo.title)
        : [],
    [activeTodo, sessionId],
  );

  // ── Speaking first (the proactive half of the voice layer) ─────────────────
  // The chain (`src/initiative.ts`) is asked once a minute and answers either
  // with a veto reason or with a decision to speak. Both the probe and the
  // action are re-assigned on every render and reached through a ref, so the
  // interval never reads a turn / gate / composer state from a stale closure —
  // which, for this feature, is the difference between "quiet" and "interrupts
  // you mid-sentence".
  const initiativeProbeRef = useRef<(() => InitiativeInput | null) | null>(null);
  const initiativeSpeakRef = useRef<
    | ((
        probe: InitiativeInput,
        decision: Extract<InitiativeDecision, { speak: true }>,
      ) => void)
    | null
  >(null);
  initiativeStateRef.current = initiativeState;
  initiativeProbeRef.current = () => {
    if (!sessionId) return null;
    const tail = messages[messages.length - 1];
    return {
      nowMs: Date.now(),
      enabled: voiceLayer.enabled,
      proactive: voiceLayer.proactive,
      streaming,
      // A turn in another conversation means the user is busy elsewhere.
      backgroundTurn: driversRef.current.size > 0,
      gateOpen: gateKind !== null,
      composing: input.trim().length > 0,
      visible: document.visibilityState === "visible",
      sessionId,
      lastActivityMs,
      lastRole: tail?.role ?? null,
      pendingTodos: resumePending,
      state: initiativeState,
    };
  };
  initiativeSpeakRef.current = (probe, decision) => {
    const gap = humanGap(decision.gapMs);
    const gapText =
      gap.unit === "minute"
        ? t("app.initiative.gapMinute", { count: gap.value })
        : gap.unit === "hour"
          ? t("app.initiative.gapHour", { count: gap.value })
          : t("app.initiative.gapDay", { count: gap.value });
    const text =
      decision.material === "plan"
        ? t("app.initiative.plan", {
            gap: gapText,
            titles: probe.pendingTodos.slice(0, 3).join(" · "),
          })
        : t("app.initiative.silence", { gap: gapText });
    const next = noteSpoke(probe);
    initiativeStateRef.current = next;
    saveInitiativeState(next);
    setInitiativeState(next);
    // The line itself comes from an ordinary turn whose user message is the
    // kickoff — the same path a fired timer takes. History, pacing, the voice
    // block and the tool loop then behave exactly as they do for a typed
    // prompt, and no second write path into the transcript has to exist.
    if (probe.sessionId) {
      setPendingAutoPrompts((prev) => [
        ...prev,
        { text, session_id: probe.sessionId as string },
      ]);
    }
  };
  useEffect(() => {
    if (!voiceLayer.enabled || !voiceLayer.proactive) return;
    const id = window.setInterval(() => {
      const probe = initiativeProbeRef.current?.();
      if (!probe) return;
      const decision = decide(probe);
      if (!decision.speak) return;
      initiativeSpeakRef.current?.(probe, decision);
    }, INITIATIVE_RULES.tickMs);
    return () => window.clearInterval(id);
  }, [voiceLayer.enabled, voiceLayer.proactive]);

  // ── The resume strip ───────────────────────────────────────────────────────
  // What is left of the plan, and when this conversation stopped moving. The
  // key is what the dismissal is remembered against: a list that changes (a new
  // `updated_at`) is a different offer, so it comes back once.
  const newestMessage = messages[messages.length - 1];
  const resumeInterrupted =
    newestMessage?.role === "assistant" &&
    (newestMessage.status === "stopped" || newestMessage.status === "error");
  const resumeKey =
    activeTodo && activeTodo.session_id === sessionId
      ? `${activeTodo.session_id}:${activeTodo.updated_at}`
      : resumeInterrupted
        ? `${sessionId}:interrupted`
        : null;
  const handleResume = useCallback(() => {
    if (!sessionId) return;
    const titles = resumePending.slice(0, 5).join(" · ");
    setPendingAutoPrompts((prev) => [
      ...prev,
      {
        text:
          resumePending.length > 0 && titles
            ? t("app.resume.prompt", { titles })
            : t("app.resume.interruptedPrompt"),
        session_id: sessionId,
      },
    ]);
    setResumeDismissed(resumeKey);
  }, [sessionId, resumePending, resumeKey, t]);

  function handleVoiceInterrupt() {
    return stopStreaming();
  }

  async function handleVoiceSendUser(text: string) {
    // Reusing a session that is still answering: stop that reply before the
    // voice utterance goes in so `sendMessage`'s streaming guard never drops it.
    if (streamingRef.current) await stopStreaming();
    sendMessageRef.current(text, { voiceUser: true });
  }

  // Speech heard while the assistant works adds to that turn instead of
  // stopping it — the same injection channel the composer's 追加 uses (a
  // background driver owns its own stream and takes the text directly). The
  // capsule's stop button is what interrupts.
  function handleVoiceInject(text: string) {
    const trimmed = text.trim();
    if (!trimmed) return;
    if (driverVisible && visibleDriver) {
      void visibleDriver.inject(trimmed);
      return;
    }
    void injectText(trimmed);
  }
  return (
    <div className={`app-layout${voiceMode ? " is-voice-bar" : ""}`}>
      {voiceMode && (
        <VoiceInputBar
          messages={messages}
          streaming={streaming}
          noticeText={notice?.text ?? null}
          onSendUser={handleVoiceSendUser}
          onInterrupt={handleVoiceInterrupt}
          onInject={handleVoiceInject}
          pendingInjections={pendingInjections}
          onClose={() => setVoiceMode(false)}
        />
      )}
      {/* The launch's own layer: drawn until the shell is ready and the
          database pass has settled (see `components/StartScreen.tsx`). */}
      {!veilGone && (
        <StartScreen
          waiting={isStartupMaintenanceBusy(maintenancePhase)}
          leaving={veilLeaving}
        />
      )}
      <TitleBar
        sleepLock={sleepLock}
        turnStartedAt={turnStartedAt}
        now={timerTick}
        onBeforeWorkspaceSwitch={closeSidebar}
        onStartVoice={
          voiceInputEnabled ? () => { void handleStartVoice(); } : undefined
        }
      />
      {markdownEditorOpen && (
        <Portal>
          <div className="markdown-editor-overlay" role="dialog" aria-modal="true" aria-label={t("app.markdownEditorAria")}>
            <div className="markdown-editor-shell">
              <div className="markdown-editor-header">
                <h3>{t("app.markdownEditorTitle")}</h3>
                <div className="markdown-editor-file" title={markdownPath}>{markdownPath}</div>
                <div className="markdown-editor-actions">
                  <button
                    type="button"
                    className="toolbar-btn"
                    onClick={handleExportMarkdownPdf}
                    disabled={markdownPdfBusy || !markdownHasContent}
                    title={t("app.markdownPdfTip")}
                  >
                    <FontAwesomeIcon
                      icon={markdownPdfBusy ? faSpinner : faPrint}
                      spin={markdownPdfBusy}
                      aria-hidden="true"
                    />
                    {t("app.markdownPdf")}
                  </button>
                  <button
                    type="button"
                    className="toolbar-btn"
                    onClick={() => setMarkdownEditorOpen(false)}
                    disabled={markdownSaving}
                  >
                    {t("common.cancel")}
                  </button>
                  <button
                    type="button"
                    className="send-btn"
                    onClick={handleSaveMarkdownEditor}
                    disabled={markdownSaving}
                  >
                    {markdownSaving ? t("common.saving") : t("common.save")}
                  </button>
                </div>
              </div>
              <div className="markdown-editor-body">
                <Suspense fallback={null}>
                  <RichMarkdownEditor
                    key={markdownEditorKey}
                    ref={markdownEditorRef}
                    content={markdownDraft}
                    onEdit={handleMarkdownEditorEdit}
                    ariaLabel={t("app.markdownEditorAria")}
                  />
                </Suspense>
              </div>
            </div>
          </div>
        </Portal>
      )}
      {/* Plan review overlay: the plan file in a masked modal, editable, with
          the feedback send and the implement go-ahead. Lazy like the other
          panels — the Markdown preview only rides in when it opens. */}
      {planReview && (
        <Suspense fallback={null}>
          <PlanReviewModal
            view={planReview}
            busy={composerBusy}
            onSubmit={handlePlanSubmit}
            onImplement={handlePlanImplement}
            onClose={() => setPlanReview(null)}
          />
        </Suspense>
      )}
      {/* Research report overlay: the conversation's research report file as
          the structured report surface (sticky outline, key findings, KPI
          cards, bar charts, sources). Read-only; lazy like the other panels. */}
      {researchOpen && researchView && (
        <Suspense fallback={null}>
          <ResearchReportModal
            view={researchView}
            onClose={() => setResearchOpen(false)}
            onNotice={setError}
          />
        </Suspense>
      )}
      {/* Update dialog — layered above the chat so a sidebar can stay open */}
      {updatePanelOpen && (
        <Portal>
          <Suspense fallback={null}>
            <UpdatePanel
              initialInfo={updateInfo}
              onInfo={setUpdateInfo}
              onClose={() => setUpdatePanelOpen(false)}
            />
          </Suspense>
        </Portal>
      )}
      {/* A plugin's own settings page (`config_page`) — the modal a `page`
          toolbar action and the plugin manager's settings section open. */}
      {pluginPageId && (
        <Portal>
          <PluginPageModal
            pluginId={pluginPageId}
            onClose={() => setPluginPageId(null)}
          />
        </Portal>
      )}
      {/* The plugin manager — a main-window modal (the Memory Monitor dialog
          geometry), not a separate webview. Opened by the Tools panel's button
          and a plugin toolbar menu's `plugin` action. */}
      {pluginManager && (
        <Portal>
          <Suspense fallback={null}>
            <PluginManagerModal
              pluginId={pluginManager.pluginId}
              onClose={closePluginManager}
            />
          </Suspense>
        </Portal>
      )}
      {/* Settings — fullscreen page layered above the chat */}
      {sidebar === "settings" && (
        <Portal>
          <div className="settings-overlay">
            <Suspense fallback={null}>
            <SettingsPanel
              sessionId={sessionId}
              turnActive={streaming}
              onClose={closeSidebar}
              onThemePreview={(theme) => {
                themeRef.current = theme ?? "auto";
                applyTheme(theme, paletteRef.current);
              }}
              onPalettePreview={(palette) => {
                paletteRef.current = palette;
                applyTheme(themeRef.current, palette);
              }}
              onGlassPreview={(glass) => {
                applyGlassEffect(glass);
              }}
              chatBackgroundUrl={chatBackgroundUrl}
              chatBackgroundMissing={chatBackgroundMissing}
              onChatBackgroundPreview={(dataUrl) => {
                void applyChatBackground(dataUrl).then((url) => {
                  setChatBackgroundUrl(url);
                  setChatBackgroundMissing(false);
                });
              }}
              onConfigSaved={(cfg) => {
                setVoiceInputEnabled(cfg.voice_input?.enabled !== false);
                const catalog = Array.from(new Set([...(cfg.model_catalog ?? []), cfg.model].filter(Boolean)));
                setAvailableModels(catalog.length > 0 ? catalog : ["gpt-4o-mini"]);
                setSelectedModel(cfg.model || "gpt-4o-mini");
                setMaxTokens(cfg.model_context_lengths?.[cfg.model] ?? cfg.model_settings?.max_tokens ?? null);
                // A "Fetch Models From API" in Settings refreshes the capability
                // metadata (and with it the badges in the input row).
                setActiveToolCount((cfg.selected_tools ?? []).length);
                setTodosToolEnabled(isTodoToolSelected(cfg.selected_tools));
                setModelMetadata(cfg.model_metadata ?? {});
                setReasoningEfforts(cfg.model_reasoning_effort ?? {});
                setSelfEvolutionMode(cfg.self_evolution_mode ?? false);
                setPinModel(cfg.pin_model ?? false);
                themeRef.current = cfg.theme ?? "auto";
                paletteRef.current = cfg.palette ?? "default";
                notifyWhenHiddenRef.current = cfg.notify_when_hidden ?? true;
                applyTheme(cfg.theme, cfg.palette);
                applyGlassEffect(cfg.glass_effect);
                // Settings changed the voice layer: the next reply follows the
                // new rhythm without a restart.
                configurePacing(cfg.voice?.enabled ?? true);
                setVoiceLayer({
                  enabled: cfg.voice?.enabled ?? true,
                  proactive: cfg.voice?.proactive ?? true,
                });
                const language = normalizeLocale(cfg.language);
                if (language) setLocale(language);
              }}
            />
            </Suspense>
          </div>
        </Portal>
      )}
      {/* Sidebar — the panels that live in the 400px dock. Settings is not one
          of them: it opens as the fullscreen page above, so the aside must not
          mount here. Its framer-motion inline `opacity: 1` would defeat the
          `body:has(> .settings-overlay)` fade in SettingsPanel.css and leave an
          empty 400px sheet visible through the translucent page (the two-tone
          seam on the settings canvas). */}
      <AnimatePresence>
      {sidebar && sidebar !== "settings" && (
        <motion.aside
          key="sidebar"
          className="sidebar"
          initial={reducedMotion ? false : SIDEBAR_HIDDEN}
          animate={SIDEBAR_SHOWN}
          exit={SIDEBAR_HIDDEN}
          transition={reducedMotion ? { duration: 0 } : SIDEBAR_SPRING}
        >
          <div className="sidebar-shell" key={sidebar}>
            <Suspense fallback={null}>
            {sidebar === "skills" && (
              <SidebarPanel>
              <SkillsPanel
                activeSkillIds={activeSkillIds}
                onToggle={(name, active) => {
                  // Two pieces of state: the persisted status (kept complete,
                  // so a missing folder can come back) and the derived list
                  // that is actually sent to the model.
                  setSkillStatus((prev) => {
                    if (!prev) return prev;
                    // Provenance is owned by the backend; the placeholder is
                    // only there to satisfy the type until the next reload.
                    const entry = prev.skills[name] ?? { enabled: false, source: "" };
                    return {
                      ...prev,
                      skills: { ...prev.skills, [name]: { ...entry, enabled: active } },
                    };
                  });
                  setActiveSkillIds((prev) =>
                    active
                      ? prev.includes(name)
                        ? prev
                        : [...prev, name]
                      : prev.filter((id) => id !== name)
                  );
                }}
                onClose={closeSidebar}
              />
              </SidebarPanel>
            )}
            {sidebar === "tools" && (
              <SidebarPanel scrollable>
              <ToolsPanel
                onClose={closeSidebar}
                onOpenPluginManager={() => setPluginManager({ pluginId: null })}
                onToolsChange={(tools) => {
                  setActiveToolCount(tools.length);
                  setTodosToolEnabled(isTodoToolSelected(tools));
                }}
              />
              </SidebarPanel>
            )}
            {sidebar === "mcp" && (
              <SidebarPanel>
              <McpPanel
                onClose={closeSidebar}
                // The setter itself, not an inline wrapper: its identity is
                // stable, so the panel's notify effect runs when its own
                // roster changes and not on every render of this component
                // (which, during a streaming reply, is once per token).
                onServersChange={setActiveMcpCount}
              />
              </SidebarPanel>
            )}
            {sidebar === "history" && (
              <SidebarPanel>
              <HistoryPanel
                currentSessionId={sessionId}
                refreshKey={historyRefreshKey}
                runningSessions={runningSessions}
                waitingSessions={waitingSessions}
                activity={sessionActivity}
                knownSkills={knownSkillNames}
                onDeletedSession={(sid) => {
                  // The open conversation was deleted and nothing is left to
                  // switch to: start a fresh one, otherwise the next message
                  // saves against the deleted id and resurrects it with only
                  // the new turns.
                  if (sid === sessionId) resetConversation();
                }}
                onLoad={openSessionInFrame}
                onClose={closeSidebar}
              />
              </SidebarPanel>
            )}
            {sidebar === "agents" && (
              <SidebarPanel>
              <AgentsPanel
                onClose={closeSidebar}
                onAgentsChange={(count) => {
                  setActiveAgentCount(count);
                  refreshAgentEmojis();
                }}
                useAgentsEnabled={useAgentsEnabled}
                onToggleUseAgents={setUseAgentsEnabled}
                autoPlanEnabled={autoPlanEnabled}
                onToggleAutoPlan={setAutoPlanEnabled}
                agentStatuses={agentStatuses}
                agentTranscripts={panelAgentTranscripts}
                onChatWithAgent={handleChatWithAgent}
                focusTask={agentFocus}
                roomFocus={agentRoom}
                sessionId={sessionId}
              />
              </SidebarPanel>
            )}
            </Suspense>
          </div>
        </motion.aside>
      )}
      </AnimatePresence>

      {/* Main chat area */}
      <div className="chat-area" onClick={handleChatAreaClick}>
        {/* Toolbar */}
        <Toolbar
          headerRef={toolbarRef}
          sidebar={sidebar}
          onTogglePanel={toggleSidebar}
          onNewChat={clearChat}
          activeAgentCount={activeAgentCount}
          activeSkillCount={activeSkillIds.length}
          activeMcpCount={activeMcpCount}
          activeToolCount={activeToolCount}
          useAgentsEnabled={useAgentsEnabled}
          runningSessionCount={runningSessionCount}
          waitingElsewhere={waitingElsewhere}
          pluginMenus={pluginMenus}
          onRunPluginMenu={runPluginMenu}
        />

        {backupExporting && (
          <div className="backup-export-progress" role="progressbar" aria-busy="true" aria-live="polite">
            <div className="backup-export-progress-label">
              {backupExportPhase === "preparing"
                ? t("app.backupExportPreparing")
                : backupExportPhase === "status"
                  ? backupExportStatus
                  : t("app.backupExportLabel")}
            </div>
            <div className="backup-export-progress-hint">{t("app.backupExportHint")}</div>
            <div className="backup-export-progress-track">
              <div className="backup-export-progress-fill" />
            </div>
          </div>
        )}

        {updateInfo?.has_update && !updateBannerDismissed && (
          <div className="update-banner" role="status">
            <span className="update-banner-text">
              {t("app.updateAvailable", {
                version: updateInfo.latest_version,
                current: updateInfo.current_version,
              })}
            </span>
            <div className="update-banner-actions">
              <button type="button" className="toolbar-btn" onClick={() => setUpdatePanelOpen(true)}>
                {t("app.viewUpdate")}
              </button>
              <button
                type="button"
                className="toolbar-btn"
                onClick={() => setUpdateBannerDismissed(true)}
              >
                {t("app.dismiss")}
              </button>
            </div>
          </div>
        )}

        {/* A timer that fired while the user was in another chat session: offer
            to move its prompt into the current input box instead of hijacking
            the conversation. */}
        {timerNotice && (
          <div className="timer-notice" role="status">
            <span className="timer-notice-text">
              {t("app.timers.otherSession", {
                label: timerNotice.label || t("app.timers.untitled"),
              })}
            </span>
            <div className="timer-notice-actions">
              <button
                type="button"
                className="toolbar-btn"
                onClick={() => {
                  setInput(timerPromptText(timerNotice));
                  setTimerNotice(null);
                  textareaRef.current?.focus();
                }}
              >
                {t("app.timers.insert")}
              </button>
              <button
                type="button"
                className="toolbar-btn"
                onClick={() => setTimerNotice(null)}
              >
                {t("app.timers.dismiss")}
              </button>
            </div>
          </div>
        )}

        {/* Warnings and errors float here — top-left of the chat window,
            between the last bar and the transcript, outside the scroll
            container. The strip has no height, so a notice never pushes the
            conversation around; the bars above it keep their own space. */}
        {notice && <ChatNotice notice={notice} onDismiss={dismissNotice} />}

        {/* Messages */}
        <div className="transcript-region">
          <div className="messages" ref={messagesRef} onScroll={handleMessagesScroll}>
            {messages.length === 0 && (
              <div className="empty-state">
                <div
                  ref={hopFaceRef}
                  className={`rabbit-hop${selfEvolutionMode ? " rabbit-hop--actionable" : ""}${
                    selfEvolutionMode && dreamState === "running" ? " rabbit-hop--sleeping" : ""
                  }`}
                  aria-hidden={selfEvolutionMode ? undefined : true}
                >
                  {/* Visual affordance only, and idle-only: during a nap the
                      hover bubble would collide with the dream bubble above the
                      face, so nothing is shown on hover/focus while maintenance
                      runs. The button's aria-label still carries the state for
                      assistive technology. Both the hint and the button
                      disappear when self-evolution mode is off — the face is
                      then a plain decorative div with no hover/click. */}
                  {selfEvolutionMode && dreamState !== "running" && (
                    <span className="rabbit-hop-hint" aria-hidden="true">
                      {t("app.dream.hint")}
                    </span>
                  )}
                  {selfEvolutionMode && dreamState === "running" && (
                    <>
                      <div className="rabbit-hop-bubble" aria-hidden="true">
                        <div className="rabbit-hop-bubble-clip">
                          <div className="rabbit-hop-dream-track">
                            {[...dreamGlyphs, ...dreamGlyphs].map((glyph, index) => (
                              <span key={index}>{glyph}</span>
                            ))}
                          </div>
                        </div>
                      </div>
                      <div className="rabbit-hop-zzz" aria-hidden="true">
                        <span>z</span>
                        <span>z</span>
                        <span>z</span>
                      </div>
                    </>
                  )}
                  <div className="rabbit-hop-runner">
                    {selfEvolutionMode ? (
                      <button
                        type="button"
                        className="rabbit-hop-bunny"
                        aria-label={
                          dreamState === "running"
                            ? t("app.dream.ariaRunning")
                            : t("app.dream.ariaStart")
                        }
                        aria-busy={dreamState === "running"}
                        onClick={handleDreamClick}
                      >
                        <RabbitFace sculpted />
                      </button>
                    ) : (
                      <div className="rabbit-hop-bunny">
                        <RabbitFace sculpted />
                      </div>
                    )}
                  </div>
                </div>
                {dreamState === "running" ? (
                  <div className="empty-dream-status" role="status" aria-live="polite">
                    <p className="empty-dream-title">{t("app.dream.statusTitle")}</p>
                    <p
                      className="empty-hint"
                      title={t(DREAM_PHASE_KEYS[dreamProgress?.phase ?? "inventory"])}
                    >
                      {t("app.dream.statusDetail", {
                        round: dreamProgress?.round ?? 1,
                        tools: dreamProgress?.toolCalls ?? 0,
                      })}
                    </p>
                  </div>
                ) : dreamResult && selfEvolutionMode ? (
                  <div className="empty-dream-result">
                    <button
                      type="button"
                      className="empty-dream-result-bubble"
                      onClick={dismissDreamResult}
                    >
                      <span className="empty-dream-result-title">
                        {t("app.dream.resultTitle")}
                      </span>
                      <span className="empty-dream-result-body">{dreamResult}</span>
                      <span className="empty-dream-result-dismiss">
                        {t("app.dream.resultDismiss")}
                      </span>
                    </button>
                  </div>
                ) : null}
                {/* The rotating tip keeps its place directly under the face —
                    it is the face's caption, and its reserved two-line height is
                    what stops a rewrap from moving the head. It stays mounted
                    while a maintenance pass runs, so the block keeps its height
                    and the nap's bubble keeps its tail against the face. */}
                {dreamState !== "running" && !(dreamResult && selfEvolutionMode) && (
                  <div
                    className={`empty-tip${tipPhase === "out" ? " empty-tip--out" : ""}`}
                    key={tipIndex}
                  >
                    {t(EMPTY_TIP_KEYS[tipIndex])}
                  </div>
                )}
                {selfEvolutionMode && dreamState !== "running" && reviewPending > 0 && (
                  <div className="empty-review-pending" role="status">
                    {t("app.dream.reviewPending", { count: reviewPending })}
                  </div>
                )}
              </div>
            )}
            {/* One Suspense for the whole transcript: `ChatMessage` and
                `ToolCallGroup` are lazy chunks, and a message cannot exist
                before the first render that needs them. The chunk is normally
                already warm (see `warmTranscriptChunk`). */}
            <Suspense fallback={null}>
            {messages.map((m) => {
              // Only the row that can actually offer a retry receives the
              // callback: its identity changes with the transcript, and handing
              // it to every row would re-render the whole history per token.
              const retryable =
                m.role === "user" && m.id === pendingRetryMessageId && !streaming;
              const newest = m.id === messages[messages.length - 1]?.id;
              return m.role === "tool_group" ? (
                <ToolCallGroup
                  key={m.id}
                  toolCalls={m.tool_calls}
                  onCancelBackground={handleCancelBackgroundTask}
                onInspect={inspectFor(m.id)}
                inspectedCallId={
                  inspector?.messageId === m.id ? inspector.callId || null : null
                }
                agentEmojis={agentEmojis}
                onOpenAgentChat={handleOpenAgentChat}
                onOpenAgentRoom={handleOpenAgentRoom}
                />
              ) : (
                // One row failing to render must not blank the transcript, so
                // every message gets its own boundary.
                <ChatMessageBoundary key={m.id}>
                  {/* The composer's `#` folder, `+` roles and `/` skills are
                      hidden in the user bubble; the composer's status bar is
                      where the conversation's choices are stated now. */}
                  <ChatMessage
                    message={m}
                    showRetry={retryable}
                    onRetry={retryable ? retryPendingUserMessage : undefined}
                    onDelete={handleDeleteMessage}
                    onFork={handleForkMessage}
                    dbId={m.dbId}
                    onCancelBackground={handleCancelBackgroundTask}
                  onInspectToolCall={handleInspectToolCall}
                  inspectedToolCallId={
                    inspector?.messageId === m.id ? inspector.callId || null : null
                  }
                    agentEmojis={agentEmojis}
                    onOpenAgentChat={handleOpenAgentChat}
                    onOpenAgentRoom={handleOpenAgentRoom}
                    onNotice={setError}
                    backgroundTasks={
                      m.role === "assistant" && newest ? backgroundTasks : undefined
                    }
                    backgroundWaiting={
                      m.role === "assistant" && newest ? backgroundWaiting : undefined
                    }
                    sessionId={sessionId}
                    todoActive={m.role === "assistant" && m.id === newestAssistantMessageId}
                    todosEnabled={todosToolEnabled}
                    planFile={
                      m.role === "assistant" && m.id === newestAssistantMessageId
                        ? planFileSummary
                        : undefined
                    }
                    onOpenPlan={
                      m.role === "assistant" && m.id === newestAssistantMessageId
                        ? handleOpenPlan
                        : undefined
                    }
                    researchFile={
                      m.role === "assistant" && m.id === newestAssistantMessageId
                        ? researchFileSummary
                        : undefined
                    }
                    onOpenResearch={
                      m.role === "assistant" && m.id === newestAssistantMessageId
                        ? handleOpenResearch
                        : undefined
                    }
                    subWorkspace={
                      m.role === "user"
                        ? subWorkspaceScope || undefined
                        : undefined
                    }
                    turnRoles={m.role === "user" ? sessionRoles : undefined}
                    turnSkills={
                      m.role === "user" ? turnSkillsByMessage.get(m.id) : undefined
                    }
                  />
                </ChatMessageBoundary>
              )
            })}
            </Suspense>
          </div>
          {/* The right dock. It lives inside the transcript's wrapper rather than
              being fixed to the window, so its height is exactly the message area:
              it never covers the toolbar above it or the composer below. The
              sheet, the hairline and the shade mirror `.sidebar` (App.css). */}
        <AnimatePresence>
          {inspectedEntry && (
              <motion.aside
                key="inspector"
                className="right-panel"
                aria-label={t("inspector.title")}
                style={{ width: `${inspectorWidth}%` }}
                initial={reducedMotion ? false : RIGHT_PANEL_HIDDEN}
                animate={SIDEBAR_SHOWN}
                exit={RIGHT_PANEL_HIDDEN}
                transition={reducedMotion ? { duration: 0 } : SIDEBAR_SPRING}
                // A click inside the panel must not reach `.chat-area`, which
                // closes the left dock — the two docks are independent.
                onClick={(event) => event.stopPropagation()}
              >
              <InspectorPanel
                entry={inspectedEntry}
                width={inspectorWidth}
                onResize={handleInspectorResize}
                onClose={closeInspector}
              />
              </motion.aside>
            )}
          </AnimatePresence>
        </div>

        {/* Input. The band no longer draws the context-usage bar along its top
            edge: the same figures ride on it as data attributes, so the token
            statistics stay observable (tests, devtools) without painting a
            line. */}
        <div
          className="input-area"
          ref={inputAreaRef}
          style={{ position: "relative", flexDirection: "column", alignItems: "stretch" }}
          data-context-usage={usagePercent}
          data-cache-hit={usageCachePercent ?? undefined}
          data-context-pending={streaming && !usageReady ? "true" : undefined}
          data-context-label={
            streaming && !usageReady ? t("chat.tokenUsage") : usageCacheTooltip
          }
        >
          {/* The unfinished plan, and the offer to pick it back up: nothing was
              said, so nothing is written into the transcript. Only while the
              turn is idle, and only while the voice layer is on. */}
          {voiceLayer.enabled && !streaming && resumeKey !== null && resumeDismissed !== resumeKey && (
            <ResumeStrip
              pending={resumePending}
              atMs={lastActivityMs}
              interrupted={resumeInterrupted}
              onResume={handleResume}
              onDismiss={() => setResumeDismissed(resumeKey)}
            />
          )}
          {timers.length > 0 && (
            <div className="timer-bar" role="status" aria-live="polite">
              <span className="timer-bar-title">
                <FontAwesomeIcon icon={faStopwatch} />
                {t("app.timers.title")}
              </span>
              <div className="timer-bar-chips">
                {timers.map((timer) => {
                  const otherSession =
                    Boolean(timer.session_id) && timer.session_id !== sessionId;
                  return (
                    <div
                      key={timer.id}
                      className={`timer-chip${otherSession ? " other-session" : ""}`}
                      title={`${t("app.timers.firesAt", {
                        time: formatFireAt(timer.fire_at),
                      })}\n${timer.message}`}
                    >
                      <span className="timer-chip-label">
                        {timer.label || t("app.timers.untitled")}
                      </span>
                      <span className="timer-chip-countdown">
                        {t("app.timers.firesIn", {
                          time: formatCountdown(timer.fire_at - timerTick),
                        })}
                      </span>
                      <button
                        type="button"
                        className="timer-chip-cancel"
                        title={t("app.timers.cancel")}
                        aria-label={t("app.timers.cancel")}
                        onClick={() => void handleCancelTimer(timer.id)}
                      >
                        <FontAwesomeIcon icon={faXmark} />
                      </button>
                    </div>
                  );
                })}
              </div>
            </div>
          )}
          {/* A convertible mention (PDF, Word/ODT, deck, workbook) converts
              before the turn starts: say which unit the backend is on instead
              of letting the composer look stuck. Same recipe as the injection
              bar — one muted row, no fill, no border. */}
          {mentionProgress && (
            <div className="mention-progress" role="status" aria-live="polite">
              <span className="mention-progress-text">
                <FontAwesomeIcon icon={faSpinner} spin aria-hidden="true" />
                {t("app.fileMention.converting", { name: mentionProgress.name })}
              </span>
              {mentionProgress.page > 0 && (
                <span className="mention-progress-detail">
                  {t(mentionUnitKey(mentionProgress.name), {
                    page: mentionProgress.page,
                    total: mentionProgress.total,
                    // Used only by the fallback wording, for a word a parser
                    // plugin invented (see `mentionUnitKey`).
                    unit: convertibleUnit(extensionOf(mentionProgress.name)),
                  })}
                </span>
              )}
              <span className="mention-progress-track" aria-hidden="true">
                <span
                  className="mention-progress-fill"
                  style={{ width: `${mentionProgress.percent}%` }}
                />
              </span>
            </div>
          )}
          {/* The composer's status bar: one quiet row above the field that
              states what the composer is set to — the `#` folder the
              conversation works in, the `+agent` roles and the `/skill` names
              the draft invokes, in the pickers' own glyphs — and carries the
              mid-turn injections waiting for the running turn's next request.
              Nothing in the tree when it has nothing to state, so a composer
              with no choices and nothing queued keeps its old height. */}
          {(hasComposerContext(composerContext) ||
            pendingInjections.length > 0 ||
            planMode ||
            researchMode) && (
            <div className="composer-statusbar">
              <TurnContextStrip
                subWorkspace={composerContext.subWorkspace}
                roles={composerContext.roles}
                skills={composerContext.skills}
                mode={planMode ? "plan" : researchMode ? "research" : undefined}
              />
              {pendingInjections.length > 0 && (
                <div className="injection-bar" role="status" aria-live="polite">
                  <span className="injection-bar-title">
                    <FontAwesomeIcon icon={faPenToSquare} />
                    {t("app.injections.title")}
                  </span>
                  {pendingInjections.map((item) => (
                    <span key={item.id} className="injection-chip" title={item.text}>
                      <span className="injection-chip-text">{item.text}</span>
                      <span className="injection-chip-state">
                        {t("app.injections.queued")}
                      </span>
                    </span>
                  ))}
                </div>
              )}
            </div>
          )}
          {/* Dragging a file in from the OS: say what is about to happen. The
              drop itself is handled by the native event (see the effect above),
              so this layer never needs pointer events. */}
          {dropActive && (
            <div className="composer-drop" role="status" aria-live="polite">
              <FontAwesomeIcon icon={faPaperclip} aria-hidden="true" />
              <span>{t("app.composer.dropHint")}</span>
            </div>
          )}
          {/* Offscreen measuring twin: same font / padding / line-height as
              `.chat-input`, fixed inline width set by `measureComposer`. Kept
              out of the layout and the a11y tree. */}
          <textarea
            ref={measureRef}
            className="chat-input chat-input-measure"
            rows={1}
            aria-hidden="true"
            tabIndex={-1}
            readOnly
            value={input}
          />
          <div
            className={`input-row${composerMultiline ? " composer-multiline" : ""}`}
            ref={inputRowRef}
          >
            <SubWorkspacePopup
              open={subWorkspaceState.open}
              items={subWorkspaceItems}
              activeIndex={subWorkspaceActiveIndex}
              loading={subWorkspaceLoading}
              query={subWorkspaceState.query}
              onHover={setSubWorkspaceIndex}
              onSelect={acceptSubWorkspace}
            />
            <SlashMentionPopup
              open={slashState.open}
              items={slashItems}
              activeIndex={slashActiveIndex}
              loading={slashLoading}
              query={slashState.query}
              onHover={setSlashIndex}
              onSelect={acceptSlash}
            />
            <FileMentionPopup
              open={mentionState.open}
              items={mentionItems}
              activeIndex={mentionActiveIndex}
              loading={workspaceFilesLoading}
              query={mentionState.query}
              onHover={setMentionIndex}
              onSelect={acceptMention}
              metadata={selectedMetadata}
            />
            <StopConfirm
              open={stopConfirmOpen}
              summarizing={stopSummaryRequested}
              onInstant={stopNow}
              onGraceful={() => void stopWithSummary()}
              onDismiss={() => setStopConfirmOpen(false)}
            />
            <textarea
              ref={textareaRef}
              className="chat-input"
              rows={1}
              value={input}
              onChange={(e) => {
                const value = e.target.value;
                setInput(value);
                const caret = e.target.selectionStart ?? value.length;
                syncMentionFromInput(value, caret);
                syncSlashFromInput(value, caret);
                syncSubWorkspaceFromInput(value, caret);
              }}
              onKeyDown={handleKeyDown}
              onFocus={requestTranscriptChunk}
              onPaste={handleComposerPaste}
              // A real blur (clicking elsewhere) dismisses the popup; the popup
              // itself accepts on `mousedown` + `preventDefault`, so choosing a
              // row never blurs the textarea.
              onBlur={() => {
                closeMention();
                closeSlash();
                closeSubWorkspace();
              }}
              // The `#` hint (and the `/` picker's agent rows) only belongs to
              // a NEW conversation: both tokens are frozen by the first send,
              // so a continuing one cannot use them and should not advertise
              // them.
              placeholder={
                composerBusy
                  ? t("app.injections.placeholder")
                  : messages.length === 0
                    ? t("app.inputPlaceholderNew")
                    : t("app.inputPlaceholder")
              }
              // Stays usable while a reply streams: Enter then adds the text to
              // the running turn instead of starting a new one.
              disabled={backupExporting}
            />
            {/* Second line of the expanded composer: the composer's own
                grammar as buttons. They only exist in the expanded state —
                the resting single line keeps the empty field, and adding a
                strip to it would narrow the measured reference width. */}
            {composerMultiline && !backupExporting && (
              <div className="composer-tools">
                <button
                  type="button"
                  className="composer-tool"
                  onClick={() => insertComposerTrigger("@")}
                >
                  <span className="composer-tool-glyph" aria-hidden="true">@</span>
                  <span className="composer-tool-label">{t("app.composer.toolFile")}</span>
                </button>
                <button
                  type="button"
                  className="composer-tool"
                  onClick={() => insertComposerTrigger("/")}
                >
                  <span className="composer-tool-glyph" aria-hidden="true">/</span>
                  <span className="composer-tool-label">{t("app.composer.toolCapability")}</span>
                </button>
                {/* The sub-workspace exists before the first send only: the
                    backend freezes it then, so a conversation that already
                    carries one cannot move. */}
                {!streaming && messages.length === 0 && !pinnedSubWorkspace && (
                  <button
                    type="button"
                    className="composer-tool"
                    onClick={() => insertComposerTrigger("#")}
                  >
                    <span className="composer-tool-glyph" aria-hidden="true">#</span>
                    <span className="composer-tool-label">{t("app.composer.toolWorkspace")}</span>
                  </button>
                )}
              </div>
            )}
            <motion.div
              className="composer-controls"
              ref={composerControlsRef}
              layout={!reducedMotion}
              transition={{ duration: 0.18, ease: [0.25, 1, 0.5, 1] }}
            >
              <ModelSelect
                // A restored model can be missing from the catalogue (Settings
                // edited it away); offering it keeps the trigger labelled
                // instead of falling back to the placeholder.
                models={
                  availableModels.includes(selectedModel)
                    ? availableModels
                    : [selectedModel, ...availableModels]
                }
                value={selectedModel}
                metadata={modelMetadata}
                title={
                  composerBusy
                    ? t("app.modelSettingsLocked")
                    : modelPinned
                      ? t("app.modelPinned")
                      : undefined
                }
                // `composerBusy` covers a background turn too: it already runs
                // with its own model, so letting this look editable would be a
                // promise the request cannot keep. `modelPinned` is the same
                // promise for a conversation whose model the pin has frozen.
                disabled={composerBusy || backupExporting || modelPinned}
                onChange={handleModelChange}
              />
              {reasoningSupported && (
                <Dropdown
                  className="reasoning-select"
                  label={t("app.reasoningDepth")}
                  title={
                    composerBusy ? t("app.modelSettingsLocked") : t("app.reasoningDepthTitle")
                  }
                  icon={faBrain}
                  compact
                  value={reasoningDisplay}
                  onChange={(next) => void handleReasoningEffortChange(next)}
                  disabled={composerBusy || backupExporting}
                  options={reasoningOptions}
                />
              )}
              <button
                className="send-btn"
                onClick={() => {
                  if (canAppend) {
                    appendComposer();
                    return;
                  }
                  if (composerBusy) {
                    // A turn holds work a cancel throws away, so Stop asks
                    // first (see `StopConfirm`); a second click folds the card
                    // away again without deciding anything.
                    setStopConfirmOpen((open) => !open);
                    return;
                  }
                  void sendMessage();
                }}
                disabled={backupExporting || (!composerBusy && !input.trim())}
                title={canAppend ? t("app.appendTitle") : undefined}
                // The popover's anchor: this button toggles it, so its own
                // click must not also count as "clicked outside" and dismiss
                // the card it just opened.
                data-stop-confirm-anchor=""
              >
                {canAppend
                  ? t("app.append")
                  : composerBusy
                    ? stopSummaryRequested
                      ? t("app.stoppingSummary")
                      : t("app.stop")
                    : t("app.send")}
              </button>
            </motion.div>
          </div>
        </div>
        {/* The turn gate — one blocking card for both approval requests and
            `todos ask` questions, scoped to the conversation whose turn it
            blocks. Mounted here (not in the composer) so it can scrim the
            transcript and the composer while the toolbar above stays usable:
            the History button is how a waiting background conversation gets
            found, and its badge is the only in-app trace it leaves. */}
        {gateKind === "confirm" && pendingConfirm && (
          <ConfirmGate
            key={pendingConfirm.request_id}
            request={pendingConfirm}
            onAnswer={respondToConfirm}
          />
        )}
        {gateKind === "ask" && pendingAsk && (
          <TodoAskPanel
            key={pendingAsk.request_id}
            request={pendingAsk}
            contextText={askContext}
            onSubmit={submitTodoAsk}
            onDismiss={dismissTodoAsk}
          />
        )}
      </div >
    </div >
  );
}
