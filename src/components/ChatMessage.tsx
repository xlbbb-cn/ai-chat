import type {
  BackgroundTaskState,
  ChatInjection,
  EmbeddedRole,
  Message,
  PlanView,
  ResearchView,
  ToolCallEntry,
} from "../types";
import {
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { BackgroundTaskGroup } from "./BackgroundTaskGroup";
import { ToolCallGroup } from "./ToolCallGroup";
import { TodoList } from "./TodoList";
import { ActivityHead, ActivityRail, type ActivityHeadState } from "./ActivityRail";
import { ImageLightbox, type PreviewImage } from "./ImageLightbox";
import { ReplyBody } from "./ReplyBody";
import { parseStoredToolCalls } from "../historyRows";
import {
  getCachedReasoning,
  loadReasoningText,
  loadRowToolCallsText,
} from "../utils/transcriptCaches";
import { exportHtmlAsPdf, type PdfExportResult } from "../utils/pdfExport";
import { saveAllFigures } from "../utils/figureCard";
import { inlineDiagramsForPrint } from "../utils/mermaidDiagrams";
import { mentionDisplayName } from "../composerFiles";
import { directiveOnlySkillText } from "../utils/composerDirectives";
import { hydrateAllBlocks } from "../utils/replyWindow";
import { createWritingIndicator, useStreamedText } from "../utils/messageStream";
import {
  buildTurnFlow,
  groupToolRounds,
  type ToolRound,
} from "../utils/turnFlow";
import { openWorkspaceTarget } from "../api";
import { takeGenerationStopped, useI18n } from "../i18n";
import type { ChatNoticeTone } from "./ChatNotice";
import {
  messageLinkFailedKey,
  messageLinkFrom,
  openMessageLink,
} from "../utils/messageLink";
import {
  FontAwesomeIcon,
  faCircleInfo,
  faClone,
  faCodeBranch,
  faFileArrowDown,
  faFileLines,
  faImages,
  faListCheck,
  faPenToSquare,
  faRotateRight,
  faTrash,
} from "../icons";
import { writeText as tauriWriteText } from "@tauri-apps/plugin-clipboard-manager";
import "./ChatMessage.css";
import {
  md,
  renderMarkdown,
  stripAttachedFileBlocks,
  contentToText,
  splitSystemNotes,
  extractEmbeddedThoughtProcess,
  formatInjectionTime,
  formatTurnMeta,
} from "../utils/messageMarkdown";

const MESSAGE_PRINT_CSS = `
      .code-block-toolbar {
        display: none !important;
      }

      .chat-figure {
        margin: 0.75em 0;
        break-inside: avoid;
      }

      .chat-figure-viewport {
        padding: 8px;
        background: #ffffff;
        border: 1px solid var(--c-border-s);
        border-radius: 4px;
      }

      .chat-figure svg,
      .chat-figure img {
        display: block;
        width: 100%;
        height: auto;
      }

      /* Same cap as the transcript: a huge viewBox letterboxes instead of
         printing hundreds of near-empty pages. */
      .chat-figure svg {
        max-height: 420px;
      }

      /* A dynamic figure prints as the frame it is; the height was measured
         live and pinned on the clone, so the page is laid out before the
         fragment finishes loading. */
      .chat-figure-frame {
        display: block;
        width: 100%;
        border: 0;
        break-inside: avoid;
      }

      .chat-figure-bar {
        margin-top: 4px;
        font-size: 11px;
        color: var(--c-muted);
      }

      /* Nothing in a printed page is clickable. */
      .chat-figure-actions,
      .chat-figure-status {
        display: none !important;
      }
`;

/**
 * The reply as standalone HTML for print / PDF.
 *
 * The markdown alone is not enough: figure cards are mounted imperatively, and
 * a 3D figure is a `<canvas>` — which a document write cannot carry. So the
 * live subtree is cloned and every canvas is frozen into an `<img>` of its own
 * pixels; a 2D figure stays vector and picks the token values up from the
 * print stylesheet.
 *
 * A Mermaid diagram is already an `<svg>` in the live subtree, so the clone
 * carries it. It is re-rendered in the printed page's own palette, though: the
 * diagram on screen has the app's colours baked in, and a dark-mode reply would
 * otherwise print light text on a dark block on a white sheet.
 */
/**
 * The reply as standalone HTML for print / PDF.
 *
 * The markdown alone is not enough: figure cards are mounted imperatively, and
 * a 3D figure is a `<canvas>` — which a document write cannot carry. So the
 * live subtrees are cloned and every canvas is frozen into an `<img>` of its
 * own pixels; a 2D figure stays vector and picks the token values up from the
 * print stylesheet.
 *
 * A turn is several prose bodies in a flow now (`utils/turnFlow.ts`), so the
 * caller hands over every `.message-content` element in reading order: the
 * printed document is the prose, one after another, exactly as the reply read
 * (the tool rows and thinking cards are working material, not the answer).
 *
 * A Mermaid diagram is already an `<svg>` in the live subtree, so the clone
 * carries it. It is re-rendered in the printed page's own palette, though: the
 * diagram on screen has the app's colours baked in, and a dark-mode reply would
 * otherwise print light text on a dark block on a white sheet.
 */
async function printableMessageHtml(
  roots: HTMLElement[],
  fallback: string,
): Promise<string> {
  if (roots.length === 0) return fallback;
  const parts: string[] = [];
  for (const root of roots) {
    // A windowed body (`utils/replyWindow.ts`) keeps its off-screen blocks as
    // empty slots; the printed page needs all of them, so every block is
    // hydrated before the clone is taken. They stay hydrated afterwards: a
    // block the user exported is one they may well scroll to next.
    hydrateAllBlocks(root);
    const clone = root.cloneNode(true) as HTMLElement;
    const canvases = Array.from(
      root.querySelectorAll<HTMLCanvasElement>(".chat-figure-canvas"),
    );
    if (canvases.length > 0) {
      const copies = Array.from(
        clone.querySelectorAll<HTMLCanvasElement>(".chat-figure-canvas"),
      );
      canvases.forEach((canvas, i) => {
        const image = document.createElement("img");
        image.className = "chat-figure-canvas";
        image.alt = "";
        try {
          image.src = canvas.toDataURL("image/png");
        } catch {
          return;
        }
        copies[i]?.replaceWith(image);
      });
    }
    // A dynamic figure is a frame, and a clone carries only its attributes: the
    // print page reloads the fragment on its own. Its height was measured live, so
    // it is pinned here — otherwise the card would print at the CSS floor and clip
    // the drawing.
    const frames = Array.from(
      root.querySelectorAll<HTMLIFrameElement>(".chat-figure-frame"),
    );
    if (frames.length > 0) {
      const copies = Array.from(
        clone.querySelectorAll<HTMLIFrameElement>(".chat-figure-frame"),
      );
      frames.forEach((frame, i) => {
        const copy = copies[i];
        if (!copy) return;
        copy.setAttribute(
          "height",
          String(Math.round(frame.getBoundingClientRect().height)),
        );
      });
    }
    try {
      await inlineDiagramsForPrint(root, clone);
    } catch (error) {
      // The clone already holds whatever was on screen; a failed re-render must
      // not cost the user the export.
      console.error("Diagram export failed", error);
    }
    parts.push(clone.innerHTML);
  }
  return parts.join("");
}

/**
 * The reply's prose as plain text: what the reader sees, one stretch per
 * block, in reading order — the same `.message-content` bodies the PDF export
 * walks. Toolbars (a code block's own Copy source button, the figure chrome)
 * are chrome, not prose, so they leave the clone; `innerText` needs layout, so
 * the clone is measured in an offscreen host that is removed again.
 */
function replyPlainText(flow: HTMLElement | null): string {
  if (!flow) return "";
  const roots = Array.from(flow.querySelectorAll<HTMLElement>(".message-content"));
  if (roots.length === 0) return "";
  const host = document.createElement("div");
  host.setAttribute("aria-hidden", "true");
  host.style.cssText =
    "position:fixed;left:-10000px;top:0;width:720px;visibility:hidden;pointer-events:none;";
  document.body.appendChild(host);
  const parts: string[] = [];
  try {
    for (const root of roots) {
      // A windowed body (`utils/replyWindow.ts`) keeps its off-screen blocks
      // as empty slots, so a clone taken before the reader scrolled down holds
      // none of their text. Hydrate first, exactly like the print/PDF path.
      hydrateAllBlocks(root);
      const clone = root.cloneNode(true) as HTMLElement;
      clone
        .querySelectorAll(".code-block-toolbar, .chat-figure-link, .chat-figure-status")
        .forEach((node) => node.remove());
      host.replaceChildren(clone);
      const text = (clone.innerText || clone.textContent || "").trim();
      if (text) parts.push(text);
    }
  } finally {
    host.remove();
  }
  return parts.join("\n\n");
}

/**
 * Hand the reply's printable HTML to the shared PDF export.
 *
 * The same route the Markdown editor takes: a real file, chosen in a save
 * dialog, printed by Rust. The caller reports the result, because only it has
 * the transcript's notice channel.
 */
function exportAssistantMessagePdf(
  contentHtml: string,
  messageId: string,
): Promise<PdfExportResult> {
  return exportHtmlAsPdf({
    title: `assistant-message-${messageId}`,
    bodyHtml: contentHtml,
    extraCss: MESSAGE_PRINT_CSS,
    // An id is not a filename: strip what Windows refuses in a path.
    defaultPath: `assistant-message-${messageId.replace(/[^\w.-]+/g, "-")}.pdf`,
  });
}

interface Props {
  message: Message;
  showRetry?: boolean;
  onRetry?: () => void;
  /**
   * Report a problem upward. The transcript has no notice of its own: exports
   * and saves fail into the app's one notice slot, like every other action.
   */
  onNotice?: (message: string, tone?: ChatNoticeTone) => void;
  onDelete?: (messageId: string) => void;
  onFork?: (messageId: string) => void;
  dbId?: number;
  /** Stop a running background tool task (its process tree is terminated). */
  onCancelBackground?: (taskId: string) => void;
  /**
   * Open one tool call in the inspector panel (the right-hand dock). Handed
   * straight to the tool card; a card without it keeps plain, unclickable rows.
   * The message the row was drawn in travels with the click: a transcript
   * page's loaded calls live inside the card, so the receiver needs to know
   * which row it came from.
   */
  onInspectToolCall?: (messageId: string, entry: ToolCallEntry) => void;
  /** The call the inspector is showing, marked on its row. */
  inspectedToolCallId?: string | null;
  /**
   * `agent_name → emoji` from the sub-agent roster: a sub-agent call card's
   * avatar (`AgentCallCard`). Absent falls back to the robot glyph.
   */
  agentEmojis?: Record<string, string>;
  /** Open one sub-agent task's conversation in the agents panel ("对话"). */
  onOpenAgentChat?: (taskId: string) => void;
  /** Open the meeting room of a sub-agent task's mission bus ("会议室"). */
  onOpenAgentRoom?: (taskId: string, busId: string) => void;
  /**
   * Live background work for this turn. Only the newest assistant message gets
   * it, so the group is drawn once — between the todo list and the body.
   */
  backgroundTasks?: BackgroundTaskState[];
  backgroundWaiting?: number;
  /**
   * The composer directives this conversation runs with: the `#`
   * sub-workspace it is pinned to and the `+agent` roles embedded into it.
   *
   * The user bubble hides their tokens — `#folder` and `+token` were typed for
   * the model, not for the reader — and the composer's status bar is where
   * the same choices are stated now (the reply no longer prints them). Every
   * user row gets the props so its bubble can hide them.
   */
  subWorkspace?: string;
  /**
   * The `+agent` roles embedded into this conversation — the snapshot its
   * first send froze — as the user bubble must hide their `+token` spellings.
   */
  turnRoles?: EmbeddedRole[];
  /**
   * `/skill` names this turn invoked, read off the user message that asked for
   * it. Hidden in that bubble like the other directives.
   */
  turnSkills?: string[];
  /** Session this message belongs to — the todo panel fetches its active list. */
  sessionId?: string;
  /**
   * Mirror the session's todo list under this message. Only the newest
   * assistant message gets it, so the list is drawn once per session.
   */
  todoActive?: boolean;
  /**
   * Whether the `todos` tool is enabled in config. With the tool off no turn
   * can advance the list, so the panel stays hidden instead of mirroring a
   * plan nobody is working on.
   */
  todosEnabled?: boolean;
  /**
   * The conversation's plan file (plan mode), mirrored under the newest
   * assistant message like the todo list: its `打开计划` button lives in the
   * document row at the tail of that message (`MessageDocActions`), instead of
   * a step in the info flow or a strip above the composer.
   */
  planFile?: Pick<PlanView, "path" | "revision" | "lines">;
  /** Open the plan review overlay from the message-tail document row. */
  onOpenPlan?: () => void;
  /**
   * The conversation's research report (research mode), mirrored under the
   * newest assistant message like the plan file: its `打开调研报告` button
   * lives in the same document row at the message tail.
   */
  researchFile?: Pick<ResearchView, "path" | "revision" | "lines">;
  /** Open the research report overlay from the message-tail document row. */
  onOpenResearch?: () => void;
}


function InjectedNote({ injection }: { injection: ChatInjection }) {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  const [overflows, setOverflows] = useState(false);
  const textRef = useRef<HTMLSpanElement>(null);

  // Skipped while open: the unfolded box is the reference for the next
  // measurement, so collapsing re-reads the clamped height.
  useLayoutEffect(() => {
    const el = textRef.current;
    if (!el || open) return;
    setOverflows(el.scrollHeight - el.clientHeight > 1);
  }, [injection.text, open]);

  return (
    <div className="message-injection">
      <span className="message-injection-head">
        <FontAwesomeIcon icon={faPenToSquare} aria-hidden="true" />
        {t("chat.injected")}
        <span className="message-injection-time">
          {formatInjectionTime(injection.created_at_ms)}
        </span>
      </span>
      <span
        ref={textRef}
        className={`message-injection-text${open ? "" : " is-folded"}`}
      >
        {injection.text}
      </span>
      {overflows && (
        <button
          type="button"
          className="inline-edit-btn message-injection-toggle"
          aria-expanded={open}
          onClick={() => setOpen((previous) => !previous)}
        >
          {t(open ? "chat.foldLess" : "chat.foldMore")}
        </button>
      )}
    </div>
  );
}

/** First-paint cap for one stored thinking trace (64 KiB). */
const THINKING_FIRST_PAINT_CHARS = 64 * 1024;
/** Shared cap for thinking markdown cache entries (in characters). */
const THINKING_HTML_CACHE_MAX_CHARS = 4_000_000;
const thinkingHtmlCache = new Map<string, string>();
let thinkingHtmlCachedChars = 0;

function shownCodeUnit(text: string, index: number): number {
  return text.charCodeAt(index);
}

/** Markdown render for settled thinking traces, shared across mounts. */
function renderReasoningCached(source: string): string {
  const hit = thinkingHtmlCache.get(source);
  if (hit !== undefined) {
    thinkingHtmlCache.delete(source);
    thinkingHtmlCache.set(source, hit);
    return hit;
  }
  const html = renderMarkdown(md, source);
  thinkingHtmlCache.set(source, html);
  thinkingHtmlCachedChars += source.length;
  while (
    thinkingHtmlCache.size > 1 &&
    (thinkingHtmlCachedChars > THINKING_HTML_CACHE_MAX_CHARS ||
      thinkingHtmlCache.size > 300)
  ) {
    const oldest = thinkingHtmlCache.keys().next();
    if (oldest.done) break;
    const key = oldest.value;
    thinkingHtmlCache.delete(key);
    thinkingHtmlCachedChars -= key.length;
  }
  return html;
}

/**
 * The turn's thinking, as the first item of the message flow.
 *
 * Same one-line header and two-row peek the card always had, but it sits
 * directly in the flow instead of being a boxed card of its own: no fill, no
 * outline, no radius — the mark and the title carry the block, and a hairline
 * alone separates an open trace from its body. The mark breathes while the
 * trace streams and freezes once the turn is over; the body is rendered only
 * while the details is open (a closed `<details>` keeps its children mounted,
 * and an eager render of every stored trace was the single largest node count
 * a loaded conversation carried).
 */
const ThinkingBlock = memo(function ThinkingBlock({
  text,
  hasCard,
  streaming,
  answerChars,
  toolCallCount,
  measuredMs,
  onRequestText,
  onNotice,
}: {
  /** The trace text; "" while a transcript page has only its sidecar. */
  text: string;
  /** The block exists from the sidecar alone, before any text is on this side. */
  hasCard: boolean;
  /** The turn is streaming right now. */
  streaming: boolean;
  /**
   * Body-text characters produced so far. Its growth ends the current round's
   * thinking phase — the clock closes the running burst there.
   */
  answerChars: number;
  /**
   * Tool calls on the turn so far. A new call ends the thinking phase the same
   * way body text does: a round may go from reasoning straight to a call.
   */
  toolCallCount: number;
  /** Persisted `reasoning_ms` of a settled turn; null while live or unknown. */
  measuredMs: number | null;
  /** A row whose page carried only the sidecar: fetch the trace text. */
  onRequestText: () => void;
  /** A refused reply link inside the trace reports here, like the body. */
  onNotice?: (message: string, tone?: ChatNoticeTone) => void;
}) {
  const { t } = useI18n();

  // The trace arrives token by token. The prose body is throttled to one
  // markdown commit per `STREAM_FLUSH_MS` (`useStreamedText`), the trace had no
  // throttle at all: every reasoning token ran markdown-it over the whole
  // trace and replaced the entire body's innerHTML. Same cadence here, and the
  // parse is cached on the throttled text so a re-render for any other reason
  // (`answerChars` growing while the answer streams) reuses the same HTML.
  // Long stored traces can run past 400 KB. Parsing a megabyte of markdown +
  // code highlighting in one synchronous render would stall the frame that
  // opens the conversation, so the first paint caps at 64 KB (the body is
  // scrollable inside `.message-reasoning-content`) with a plain text button
  // below to render the rest on demand. Streaming traces keep streaming whole.
  const streamedText = useStreamedText(text, streaming);
  const [showFullTrace, setShowFullTrace] = useState(false);
  const isCapped = !streaming && !showFullTrace && streamedText.length > THINKING_FIRST_PAINT_CHARS;
  const shownText = useMemo(() => {
    if (!isCapped) return streamedText;
    let cut = THINKING_FIRST_PAINT_CHARS;
    // Never split a surrogate pair at the cut.
    const lastUnit = shownCodeUnit(streamedText, cut - 1);
    if (lastUnit >= 0xd800 && lastUnit <= 0xdbff) cut -= 1;
    return streamedText.slice(0, cut);
  }, [isCapped, streamedText]);
  const reasoningHtml = useMemo(
    () => (shownText ? renderReasoningCached(shownText) : ""),
    [shownText],
  );
  const showFullButton =
    !streaming && !showFullTrace && text.length > THINKING_FIRST_PAINT_CHARS;

  // The trace is no longer behind a per-step disclosure (PATCH v2.18): the step
  // always shows its body, so a row whose page carried only the sidecar asks
  // for the text as soon as it mounts (the caller guards the repeat). The
  // activity panel head folds the whole run, this step included.
  useEffect(() => {
    if (!text) onRequestText();
  }, [text, onRequestText]);

  // Live reasoning clock, for the turn that is streaming right now. The
  // persisted measurement passed in as `measuredMs` takes over at turn end.
  //
  // Accumulated per reasoning burst, not once per turn: a tool round ends the
  // thinking phase and the next round starts it again, and the backend counts
  // each round's `reasoning_ms` separately (summed into the row's
  // `usage_meta`). A burst opens when the trace text grows and closes at that
  // round's first body text or first tool call, so a tool round and the answer
  // that follows never inflate the number — and a later round's reasoning
  // resumes the clock instead of freezing it.
  const [clock, setClock] = useState<{
    committed: number;
    start: number | null;
  }>({ committed: 0, start: null });
  const seenRef = useRef({ text: 0, answer: 0, tools: 0 });
  useEffect(() => {
    const seen = seenRef.current;
    const textLen = text.length;
    const answerLen = answerChars;
    const toolCount = toolCallCount;
    seenRef.current = { text: textLen, answer: answerLen, tools: toolCount };
    if (!streaming) return;
    const now = Date.now();
    const textGrew = textLen > seen.text;
    const answerGrew = answerLen > seen.answer;
    const toolsGrew = toolCount > seen.tools;
    setClock((previous) => {
      let { committed, start } = previous;
      // New body text or a new tool call ends this round's thinking phase.
      if ((answerGrew || toolsGrew) && start !== null) {
        committed += now - start;
        start = null;
      }
      // Growing reasoning opens a burst unless one is still running. Opening
      // after a close is what lets the next round's thinking count again.
      if (textGrew && start === null) start = now;
      if (start === previous.start && committed === previous.committed) {
        return previous;
      }
      return { committed, start };
    });
  }, [text, answerChars, toolCallCount, streaming]);
  // Tick only while a burst is open; the readout is committed time plus the
  // running burst.
  const [nowTick, setNowTick] = useState(() => Date.now());
  useEffect(() => {
    const start = clock.start;
    if (!streaming || start === null) return;
    setNowTick(Date.now());
    const id = window.setInterval(() => setNowTick(Date.now()), 200);
    return () => window.clearInterval(id);
  }, [streaming, clock.start]);
  const reasoningElapsed =
    clock.start !== null
      ? clock.committed + Math.max(0, nowTick - clock.start)
      : clock.committed > 0
        ? clock.committed
        : null;
  const displayedReasoningMs = measuredMs ?? reasoningElapsed;
  const reasoningSeconds =
    displayedReasoningMs === null
      ? null
      : `${(displayedReasoningMs / 1000).toFixed(1)}s`;

  const state = streaming ? "working" : "done";

  if (!hasCard) return null;

  return (
    <li className="step message-reasoning" data-status={state}>
      <ActivityRail state={state} />
      <div className="step-body">
        <div className="step-title-row">
          <span className="step-title">{t("chat.thoughtProcess")}</span>
          {reasoningSeconds !== null && (
            <span className="step-time">{reasoningSeconds}</span>
          )}
        </div>
        {text && (
          <div
            className="message-reasoning-content"
            onClick={(e) => {
              const link = messageLinkFrom(e.target);
              if (!link) return;
              e.preventDefault();
              openMessageLink(link).catch((error) => {
                onNotice?.(
                  t(messageLinkFailedKey(link), { error: String(error) }),
                  "warning",
                );
              });
            }}
            onKeyDown={(e) => {
              if (e.key !== "Enter" && e.key !== " ") return;
              const link = messageLinkFrom(e.target);
              if (!link) return;
              e.preventDefault();
              openMessageLink(link).catch((error) => {
                onNotice?.(
                  t(messageLinkFailedKey(link), { error: String(error) }),
                  "warning",
                );
              });
            }}
            dangerouslySetInnerHTML={{ __html: reasoningHtml }}
          />
        )}
        {showFullButton && (
          <button
            type="button"
            className="message-reasoning-more"
            onClick={() => setShowFullTrace(true)}
          >
            {t("chat.reasoningShowFull", {
              size: Math.ceil(text.length / 1024),
            })}
          </button>
        )}
      </div>
    </li>
  );
});

/**
 * The writing pen when the flow has no live prose body to hold it: a tool round
 * is running, or the next round's first token has not arrived yet. It keeps the
 * pen at the flow's live edge — below the newest tool rows, at the end of the
 * body — instead of letting it vanish between rounds or jump up into prose the
 * reader has already passed.
 *
 * The pen inside a body is placed by `ReplyBody` at the end of the streamed
 * text; this is the same element, on its own line where that text will go on.
 */
function FlowWritingTail() {
  const hostRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const host = hostRef.current;
    if (!host) return;
    const pen = createWritingIndicator();
    host.appendChild(pen);
    return () => {
      pen.remove();
    };
  }, []);
  return <div className="message-flow-tail" ref={hostRef} aria-hidden="true" />;
}

/**
 * The document row at the tail of the assistant message: the `打开计划` and
 * `打开调研报告` buttons, each shown only when the conversation has that
 * document (plan mode's plan file, research mode's report file). Mirrored
 * only under the newest assistant message, like the todo list, so the
 * documents stay reachable from the transcript — and neither document takes a
 * step in the info flow or a strip above the composer.
 */
function MessageDocActions({
  plan,
  research,
  onOpenPlan,
  onOpenResearch,
}: {
  plan?: Pick<PlanView, "path" | "revision" | "lines">;
  research?: Pick<ResearchView, "path" | "revision" | "lines">;
  onOpenPlan?: () => void;
  onOpenResearch?: () => void;
}) {
  const { t } = useI18n();
  if (!(plan && onOpenPlan) && !(research && onOpenResearch)) return null;
  return (
    <div className="message-doc-actions">
      {plan && onOpenPlan && (
        <button
          type="button"
          className="message-doc-btn"
          onClick={() => void onOpenPlan()}
          title={t("app.planMode.strip", {
            revision: plan.revision,
            lines: plan.lines,
          })}
        >
          <FontAwesomeIcon icon={faListCheck} aria-hidden="true" />
          <span>{t("app.planMode.open")}</span>
        </button>
      )}
      {research && onOpenResearch && (
        <button
          type="button"
          className="message-doc-btn"
          onClick={() => void onOpenResearch()}
          title={t("app.researchMode.strip", {
            revision: research.revision,
            lines: research.lines,
          })}
        >
          <FontAwesomeIcon icon={faFileLines} aria-hidden="true" />
          <span>{t("app.researchMode.open")}</span>
        </button>
      )}
    </div>
  );
}

function ChatMessageRow({
  message,
  showRetry = false,
  onRetry,
  onNotice,
  onDelete,
  onFork,
  dbId,
  onCancelBackground,
  onInspectToolCall,
  inspectedToolCallId,
  agentEmojis,
  onOpenAgentChat,
  onOpenAgentRoom,
  backgroundTasks,
  backgroundWaiting,
  subWorkspace,
  turnRoles,
  turnSkills,
  sessionId,
  todoActive,
  todosEnabled = true,
  planFile,
  onOpenPlan,
  researchFile,
  onOpenResearch,
}: Props) {
  const { t, locale } = useI18n();
  // Stable per message: the callback reaches a memoised tool card, and a fresh
  // closure per render would re-render every card on every streamed token.
  const handleInspectToolCall = useCallback(
    (entry: ToolCallEntry) => onInspectToolCall?.(message.id, entry),
    [onInspectToolCall, message.id],
  );
  const isUser = message.role === "user";
  const isAssistant = message.role === "assistant";
  /**
   * The `+token` spellings of the roles, as the user bubble must hide them. A
   * snapshot taken before the token was recorded falls back to the role name —
   * which is what the composer offered whenever the name was token-safe.
   */
  const directiveAgentTokens = (turnRoles ?? [])
    .map((role) => role.token || role.name)
    .filter((token) => token.length > 0);
  // Display text: collapse multimodal parts to their textual portion.
  const textContent = contentToText(message.content);
  // A user turn is literal: no markdown, and the inlined attachment bodies are
  // stripped (their bytes are already named by the `@mention` token).
  const userDisplayContent = isUser ? stripAttachedFileBlocks(textContent) : "";
  // Directives are hidden from the bubble, so a message that was only a
  // `/skill` token would leave it blank; show the invoked skill's name
  // instead (`directiveOnlySkillText`). Any message with prose of its own
  // keeps the usual hiding.
  const userBubbleText = isUser
    ? directiveOnlySkillText(userDisplayContent, {
        subWorkspace,
        agentTokens: directiveAgentTokens,
        skills: turnSkills,
      }) ?? userDisplayContent
    : "";
  // Notes *about* this turn rather than model output, lifted out of the reply
  // so they render as one footnote card at the end of the turn instead of
  // interrupting the prose:
  //  - `[System] …` paragraphs the backend injected (context compression,
  //    output-token continuation, todo suspension);
  //  - the stop marker the app itself appends when the user presses Stop
  //    (`App.tsx`, `backgroundTurns.ts`), which is UI-only and removed from the
  //    model context on replay.
  // With a flowing turn the prose arrives in several stretches (between tool
  // rounds), so each stretch is parsed and the notes are gathered in order.
  // An attachment is named, never listed: every file is already called by the
  // accent `@name` token in the body (`highlightFileMentions`), so a chip row
  // underneath only repeats it — and repeated the machine path before the
  // mention was renamed. An image is the one exception: it *is* the content,
  // so it stays visible as a thumbnail.
  const imageAttachments = isUser
    ? (message.attachments ?? []).filter(
        (a) => a.kind === "image" && Boolean(a.data_url),
      )
    : [];
  // Background tool results reach the model through the injection list, but
  // they are not conversation: a turn shows only what was actually said, so
  // they are filtered out of the transcript here.
  const visibleInjections = (message.injections ?? []).filter(
    (injection) => injection.kind !== "background_result",
  );
  // A legacy row embeds its thought block at the head of the content as a
  // `<details>` element (the marker predates `reasoning_content`).
  const embeddedThought = extractEmbeddedThoughtProcess(textContent);
  // A transcript page hands over the *sidecar* of a thinking block — its size
  // and the tail window the peek reads — instead of the text, which is the
  // largest payload a turn stores (see `db::archive` in the Rust side). The body
  // is fetched the first time the block is opened, by row id.
  // `embeddedThought.reasoningContent` is "" — not nullish — when the text
  // embeds no `<details>` block. An empty string therefore has to count as
  // "no body on this side too": with `??` it short-circuits and the body the
  // block fetched by row id could never render.
  const storedReasoning =
    message.reasoning_content || embeddedThought.reasoningContent || null;
  const [loadedReasoning, setLoadedReasoning] = useState<string | null>(() =>
    !storedReasoning && message.dbId !== undefined
      ? getCachedReasoning(message.dbId) ?? null
      : null,
  );
  // The call list a transcript page did not send (see `tool_calls_digest`).
  // The flow already draws every round in place from `message.tool_calls`
  // (anchored stubs built from the digest); the full list — with outcome
  // previews, errors and timings — is fetched only when the reader opens a
  // round, at most once per row, and cached across remounts.
  const [loadedToolCalls, setLoadedToolCalls] = useState<ToolCallEntry[] | null>(null);
  const [toolListLoaded, setToolListLoaded] = useState(false);
  const toolLoadRef = useRef<Promise<string | null> | null>(null);
  const requestFullToolCalls = useCallback(() => {
    if (
      toolListLoaded ||
      !message.tool_calls_digest ||
      message.dbId === undefined
    ) {
      return;
    }
    if (!toolLoadRef.current) {
      toolLoadRef.current = loadRowToolCallsText(message.dbId).catch(() => null);
    }
    toolLoadRef.current.then((raw) => {
      if (raw) {
        const parsed = parseStoredToolCalls(raw);
        if (parsed) setLoadedToolCalls(parsed);
      }
      setToolListLoaded(true);
    });
  }, [toolListLoaded, message.tool_calls_digest, message.dbId]);
  const reasoningContent = storedReasoning ?? loadedReasoning ?? "";
  // The thinking block exists from the sidecar alone, before a single character
  // of the trace is on this side.
  const hasThinkingCard =
    Boolean(storedReasoning) || (message.reasoning_chars ?? 0) > 0;

  // The body of the turn as the model wrote it: a legacy row that embeds its
  // thought block keeps only the part after it.
  const assistantSource =
    !message.reasoning_content && embeddedThought.reasoningContent
      ? embeddedThought.mainContent
      : textContent;
  // The turn as a flow (`utils/turnFlow.ts`): each tool round is anchored at the
  // body-text offset it opened at, and the prose is cut there — round's prose,
  // its calls, next round's prose, … Anchored digest stubs already place the
  // rounds in the flow, so the cut is the same before the full list arrives.
  const flowCalls = loadedToolCalls ?? message.tool_calls;
  const rounds = useMemo(
    () => (isAssistant ? groupToolRounds(flowCalls) : []),
    [isAssistant, flowCalls],
  );
  const flow = useMemo(
    () => (isAssistant ? buildTurnFlow(assistantSource, rounds) : []),
    [isAssistant, assistantSource, rounds],
  );

  // Lift the notes out of every stretch of prose, in order; a stretch that held
  // nothing but a note (or whitespace) drops out of the flow.
  const flowNotes: string[] = [];
  let flowStopped = false;
  const flowView: Array<
    | { kind: "text"; key: string; text: string }
    | { kind: "tools"; key: string; round: ToolRound }
  > = [];
  for (const item of flow) {
    if (item.kind === "tools") {
      flowView.push(item);
      continue;
    }
    const stopped = takeGenerationStopped(item.text);
    if (stopped.stopped) flowStopped = true;
    const split = splitSystemNotes(stopped.body);
    flowNotes.push(...split.notes);
    if (split.body.trim()) {
      flowView.push({ kind: "text", key: item.key, text: split.body });
    }
  }
  const systemNotes = isAssistant ? flowNotes : [];
  // A stopped turn with no text at all was persisted without the marker (there
  // is no content to carry it), so the turn's own status is the second signal.
  const turnStopped =
    isAssistant && (flowStopped || message.status === "stopped");
  // The app lost this turn's terminal event and settled the row itself, or the
  // process went away mid-answer. Neither is the user pressing Stop, so the
  // reply must not claim it was stopped — it reads as interrupted.
  const turnInterrupted = isAssistant && message.status === "interrupted";
  const replyStreaming = isAssistant && Boolean(message.streaming);
  // Only the flow's *last* item can be the stretch still receiving tokens; every
  // text item before it is settled prose between two tool rounds. When a tool
  // round ends the flow (or the tail is still empty: the next round's first
  // token has not arrived), there is no live body at all — the settled prose
  // above the tool rows must not inherit the live flag and the writing pen.
  const flowTail = flow.length > 0 ? flow[flow.length - 1] : null;
  const liveTextKey = flowTail && flowTail.kind === "text" ? flowTail.key : null;
  const hasReplyBody = flowView.some((item) => item.kind === "text");
  const liveBodyShown =
    liveTextKey !== null &&
    flowView.some((item) => item.kind === "text" && item.key === liveTextKey);
  // The pen always sits at the end of the body, below the newest tool rows:
  // inside the live body when one is on screen, else as the flow's own tail.
  const showWritingTail = replyStreaming && !liveBodyShown;

  // Body-text characters so far. The thinking clock reads its growth: body
  // text arriving ends the current round's thinking phase, which is where the
  // backend closes that round's `reasoning_ms`.
  const answerChars =
    typeof message.content === "string"
      ? message.content.length
      : message.content.reduce(
          (sum, part) => sum + (part.type === "text" ? part.text.length : 0),
          0,
        );
  // Once the turn is over the persisted measurement wins: `reasoning_ms` is the
  // backend's per-request thinking phase, summed over the turn and stored in the
  // row's `usage_meta` (`chat-usage` → `settleTurnStats`), so a reloaded
  // conversation prints the same number the live block printed. While the turn
  // streams that field does not exist yet and the block's own clock runs instead.
  const measuredReasoningMs =
    !message.streaming && message.usage_meta?.reasoning_ms != null
      ? message.usage_meta.reasoning_ms
      : null;

  // The first open of a sidecar-only row asks for the trace text, once.
  const requestReasoningRowId = message.dbId;
  const reasoningRequestRef = useRef(false);
  const requestReasoningText = useCallback(() => {
    if (storedReasoning || loadedReasoning !== null || requestReasoningRowId === undefined) return;
    if (reasoningRequestRef.current) return;
    reasoningRequestRef.current = true;
    loadReasoningText(requestReasoningRowId)
      .then((text) => setLoadedReasoning(text))
      .catch(() => {
        // Allow a retry if the shared read failed; do not loop on mount.
        reasoningRequestRef.current = false;
      });
  }, [storedReasoning, loadedReasoning, requestReasoningRowId]);

  // The imperative body machinery lives in `ReplyBody.tsx`: one body per
  // stretch of prose in the flow, plus the single body of a user turn. What the
  // message itself still owns is the viewer and the flow container the export
  // and save-all actions read.
  /** The picture the full-window viewer is showing, if any. */
  const [preview, setPreview] = useState<PreviewImage | null>(null);
  /** The `<img>` the viewer was opened from: focus goes back there on close. */
  const previewTriggerRef = useRef<HTMLImageElement | null>(null);
  /** The assistant flow container: its `.message-content` bodies feed export and save-all. */
  const flowRef = useRef<HTMLDivElement>(null);
  /**
   * Scopes (bodies) that rendered a savable drawing. The message-level "save
   * all figures" action is shown while any body of the turn reports one.
   */
  const drawingScopesRef = useRef(new Set<string>());
  const [, setDrawingsVersion] = useState(0);
  const reportDrawings = useCallback((scope: string, has: boolean) => {
    const scopes = drawingScopesRef.current;
    if (has === scopes.has(scope)) return;
    if (has) scopes.add(scope);
    else scopes.delete(scope);
    setDrawingsVersion((value) => value + 1);
  }, []);
  const hasSavableDrawings = drawingScopesRef.current.size > 0;

  /**
   * Open the full-window viewer on a picture in this message.
   *
   * A local image is a 1×1 placeholder until the sandbox answers
   * (`hydrateLocalImages` marks the element once its data URL is in place), so
   * an unmarked one is refused — opening it would show a transparent pixel.
   * Everything else the body shows is already loadable, and the viewer is
   * handed the same src: the picture is never read twice.
   */
  const openImagePreview = useCallback((img: HTMLImageElement) => {
    const local = img.dataset.localSrc ?? "";
    if (local && img.dataset.hydrated !== "1") return;
    const src = img.currentSrc || img.src;
    if (!src) return;
    previewTriggerRef.current = img;
    setPreview({ src, alt: img.alt || local, local: local || undefined });
  }, []);

  const closeImagePreview = useCallback(() => {
    const trigger = previewTriggerRef.current;
    previewTriggerRef.current = null;
    setPreview(null);
    // Streaming may have rebuilt the body meanwhile; a detached element simply
    // takes no focus.
    if (trigger?.isConnected) trigger.focus();
  }, []);

  // Copy the reply's visible prose (the `.message-content` bodies, in reading
  // order). Code blocks keep their own Copy source button for the Markdown.
  const copyReply = useCallback(async () => {
    const text = replyPlainText(flowRef.current);
    if (!text) return;
    try {
      await tauriWriteText(text);
    } catch {
      await navigator.clipboard?.writeText(text).catch(() => {});
    }
    onNotice?.(t("common.copied"), "info");
  }, [onNotice, t]);

  // ── The activity panel head (PATCH v2.18) ──────────────────────────────
  // One head per turn, on the first activity panel the flow opens — the demo's
  // `activity-head`: the state glyph, the label ("正在思考" → "思考了 N 秒"), a
  // muted summary of what the turn touched, the live wall clock and the chevron
  // that folds the panel to its one-line inline form. The turn's clock is the
  // wall clock of the streaming turn; a settled turn reads the persisted
  // `usage_meta.duration_ms` (the figure the turn meta prints), and a row
  // settled without one keeps the clock the head measured live.
  const [activityOpen, setActivityOpen] = useState(true);
  const [turnNow, setTurnNow] = useState(() => Date.now());
  const streamStartRef = useRef<number | null>(null);
  useEffect(() => {
    if (!message.streaming) return;
    if (streamStartRef.current === null) streamStartRef.current = Date.now();
    setTurnNow(Date.now());
    const id = window.setInterval(() => setTurnNow(Date.now()), 500);
    return () => window.clearInterval(id);
  }, [message.streaming]);
  const [settledDurationMs, setSettledDurationMs] = useState<number | null>(
    null,
  );
  useEffect(() => {
    if (message.streaming) return;
    if (message.usage_meta?.duration_ms != null) return;
    if (streamStartRef.current === null) return;
    setSettledDurationMs(Date.now() - streamStartRef.current);
  }, [message.streaming, message.usage_meta?.duration_ms]);
  const turnDurationMs = message.streaming
    ? streamStartRef.current !== null
      ? Math.max(0, turnNow - streamStartRef.current)
      : null
    : (message.usage_meta?.duration_ms ?? settledDurationMs);
  const turnSeconds =
    turnDurationMs === null ? null : Math.floor(turnDurationMs / 1000);
  const activityHeadStatus: ActivityHeadState = message.streaming
    ? "working"
    : message.status === "error"
      ? "error"
      : "done";
  const activityLabel = message.streaming
    ? t("chat.activityWorking")
    : turnSeconds !== null
      ? t("chat.activityDone", { seconds: turnSeconds })
      : t("chat.activityDoneNoTime");
  const activityTimer = turnSeconds === null ? null : `${turnSeconds}s`;
  // The todo figures live in `TodoList`'s own subscription and are reported up
  // for the summary; the callback keeps the state reference when nothing moved.
  const [todoCounts, setTodoCounts] = useState<{
    completed: number;
    total: number;
  } | null>(null);
  const handleTodoProgress = useCallback(
    (progress: { completed: number; total: number } | null) => {
      setTodoCounts((previous) => {
        if (previous === progress) return previous;
        if (
          previous &&
          progress &&
          previous.completed === progress.completed &&
          previous.total === progress.total
        ) {
          return previous;
        }
        return progress;
      });
    },
    [],
  );
  const runningBackgroundCount =
    backgroundTasks?.filter((task) => task.status === "running").length ?? 0;
  const activitySummary = [
    (flowCalls?.length ?? 0) > 0
      ? t("chat.activitySummaryCalls", { count: flowCalls?.length ?? 0 })
      : null,
    todoCounts
      ? t("chat.activitySummaryTodos", {
          done: todoCounts.completed,
          total: todoCounts.total,
        })
      : null,
    runningBackgroundCount > 0
      ? t("chat.activitySummaryBackground", {
          count: runningBackgroundCount,
        })
      : null,
  ]
    .filter(Boolean)
    .join(" · ");

  // The turn's flow as nodes (PATCH v2.17; demo-aligned in PATCH v2.18):
  // consecutive interaction blocks — thinking, the plan, the plan file, each
  // tool round, background work — gather into one `.activity` panel: an
  // optional head (the turn's first panel) and one `<ol class="steps">` where
  // each block is a `.step` on the shared rail. A stretch of prose (or the
  // pen's own line) breaks the run and stays bare on the canvas, so the answer
  // still reads as text between the panels.
  const flowNodes: ReactNode[] = [];
  {
    const entries: Array<{ step: boolean; key: string; node: ReactNode }> = [];
    if (hasThinkingCard) {
      entries.push({
        step: true,
        key: "think",
        node: (
          <ThinkingBlock
            key="think"
            text={reasoningContent}
            hasCard={hasThinkingCard}
            streaming={Boolean(message.streaming)}
            answerChars={answerChars}
            toolCallCount={flowCalls?.length ?? 0}
            measuredMs={measuredReasoningMs}
            onRequestText={requestReasoningText}
            onNotice={onNotice}
          />
        ),
      });
    }
    // The plan sits after the thinking and before the first step; only the
    // newest assistant row mirrors the session's list.
    if (todoActive) {
      entries.push({
        step: true,
        key: "todos",
        node: (
          <TodoList
            key="todos"
            sessionId={sessionId}
            active={todoActive}
            todosEnabled={todosEnabled}
            onProgress={handleTodoProgress}
          />
        ),
      });
    }
    for (const item of flowView) {
      entries.push(
        item.kind === "text"
          ? {
              step: false,
              key: `text:${item.key}`,
              node: (
                <ReplyBody
                  key={`${message.id}:${item.key}`}
                  scope={`${message.id}:${item.key}`}
                  text={item.text}
                  streaming={replyStreaming && item.key === liveTextKey}
                  onOpenImage={openImagePreview}
                  onNotice={onNotice}
                  onDrawings={reportDrawings}
                />
              ),
            }
          : {
              step: true,
              key: `tools:${item.key}`,
              node: (
                <ToolCallGroup
                  key={item.key}
                  toolCalls={
                    loadedToolCalls
                      ? item.round.entries.map((stub) => {
                          if (!stub.task_id) return stub;
                          const full = loadedToolCalls.find(
                            (candidate) => candidate.task_id === stub.task_id,
                          );
                          return full
                            ? { ...full, text_at: stub.text_at ?? full.text_at }
                            : stub;
                        })
                      : item.round.entries
                  }
                  onOpen={
                    toolListLoaded || !message.tool_calls_digest
                      ? undefined
                      : requestFullToolCalls
                  }
                  onCancelBackground={onCancelBackground}
                  onInspect={onInspectToolCall ? handleInspectToolCall : undefined}
                  inspectedCallId={inspectedToolCallId}
                  agentEmojis={agentEmojis}
                  onOpenAgentChat={onOpenAgentChat}
                  onOpenAgentRoom={onOpenAgentRoom}
                />
              ),
            },
      );
    }
    // The pen is always the last thing the body shows while the turn streams:
    // a live prose body carries it inline, and between rounds it waits here,
    // under the newest tool rows. Its own line is prose-like, not a step, so
    // it breaks an activity run like a paragraph does.
    if (showWritingTail) {
      entries.push({ step: false, key: "pen", node: <FlowWritingTail key="pen" /> });
    }
    // Background work is live status, not a step in the past: it closes the
    // flow at the live edge, so it never jumps up into prose the reader has
    // already scrolled past.
    if (backgroundTasks !== undefined) {
      entries.push({
        step: true,
        key: "background",
        node: (
          <BackgroundTaskGroup
            key="background"
            tasks={backgroundTasks}
            waiting={backgroundWaiting ?? 0}
            sessionId={sessionId}
            onCancelTask={onCancelBackground}
          />
        ),
      });
    }

    let run: ReactNode[] = [];
    let runKey = "";
    // The head goes on the first panel the turn opens; a panel after prose is
    // a continuation of the same turn and has none.
    let headPlaced = false;
    const flushRun = () => {
      if (run.length === 0) return;
      const withHead = !headPlaced;
      headPlaced = true;
      const steps = run;
      run = [];
      flowNodes.push(
        <section
          className="activity"
          key={`activity:${runKey}`}
          data-status={withHead ? activityHeadStatus : undefined}
          data-open={withHead ? String(activityOpen) : undefined}
          aria-label={withHead ? t("chat.activityRegion") : undefined}
        >
          {withHead && (
            <ActivityHead
              state={activityHeadStatus}
              label={activityLabel}
              summary={activitySummary || undefined}
              timer={activityTimer}
              open={activityOpen}
              onToggle={() => setActivityOpen((value) => !value)}
            />
          )}
          {(!withHead || activityOpen) && (
            <div className="activity-body">
              <ol className="steps">{steps}</ol>
            </div>
          )}
        </section>,
      );
    };
    for (const entry of entries) {
      if (entry.step) {
        if (run.length === 0) runKey = entry.key;
        run.push(entry.node);
      } else {
        flushRun();
        flowNodes.push(entry.node);
      }
    }
    flushRun();
  }

  return (
    <div className={`chat-message-shell ${isUser ? "user" : "assistant"}`}>
      <div className={`chat-message ${isUser ? "user" : "assistant"}`}>
        {isUser ? (
          <ReplyBody
            scope={String(message.id)}
            text={userBubbleText}
            streaming={false}
            plain
            subWorkspace={subWorkspace}
            directiveAgents={directiveAgentTokens}
            skills={turnSkills}
            onOpenImage={openImagePreview}
            onNotice={onNotice}
          />
        ) : (
          /* The assistant turn is a flow: its thinking, its plan, each tool
             round and each stretch of prose sit in one column, in the order
             they happened (`utils/turnFlow.ts`). The interaction blocks of a
             run share one activity panel (PATCH v2.17) and stand on its rail;
             the prose between runs stays bare on the canvas. */
          <div className="message-flow" ref={flowRef}>
            {flowNodes}
          </div>
        )}
        {/* The document row: the plan and research report open buttons on a
            line of their own at the tail of the assistant message (only the
            newest assistant row mirrors them, like the todo list above). */}
        {isAssistant && (
          <MessageDocActions
            plan={planFile}
            research={researchFile}
            onOpenPlan={onOpenPlan}
            onOpenResearch={onOpenResearch}
          />
        )}
        {/* Notes about this turn: one flat card at the end of the reply, so
            compression / continuation / todo suspension and a stopped turn read
            as a footnote instead of breaking up the prose. The stop line comes
            last because it is what ended the turn. The card is a sibling (not
            part of `.message-content`), which also keeps it out of the PDF
            export and out of the markdown pipeline. */}
        {isAssistant && (systemNotes.length > 0 || turnStopped || turnInterrupted) && (
          <div className="message-system-notes" role="note">
            <div className="message-system-notes-head">
              <FontAwesomeIcon icon={faCircleInfo} aria-hidden="true" />
              {t("chat.systemNotes")}
            </div>
            {systemNotes.map((note, index) => (
              <p className="message-system-note" key={`${index}-${note}`}>
                {note}
              </p>
            ))}
            {turnStopped && (
              <p className="message-system-note">{t("chat.stoppedNote")}</p>
            )}
            {turnInterrupted && (
              <p className="message-system-note">{t("chat.interruptedNote")}</p>
            )}
          </div>
        )}
        {/* Information the user pushed into this turn while it was running.
            One turn stays one bubble, so the block sits under the reply and
            states when the model actually received it. Background task
            results are replayed into the model history but stay out of the
            transcript (see `visibleInjections`). */}
        {isAssistant && visibleInjections.length > 0 && (
          <div className="message-injections">
            {visibleInjections.map((injection) => (
              <InjectedNote key={injection.id} injection={injection} />
            ))}
          </div>
        )}
        {imageAttachments.length > 0 && (
          <div className="message-attachments">
            {imageAttachments.map((att, i) => (
              <button
                key={`${att.name}-${i}`}
                type="button"
                className="message-attachment-thumb"
                title={mentionDisplayName(att.name)}
                onClick={() => {
                  // A thumb has no `<img>` in the body to hand focus back to.
                  previewTriggerRef.current = null;
                  setPreview({
                    // The filter above keeps only thumbs that carry one.
                    src: att.data_url!,
                    alt: mentionDisplayName(att.name),
                  });
                }}
              >
                <img src={att.data_url} alt={mentionDisplayName(att.name)} />
              </button>
            ))}
          </div>
        )}
      </div>

      {/* Message action buttons (delete / fork / export).
          The user's retry lives in the same outside-the-bubble row, aligned
          to its own edge — the card stays a pure content block. A failed turn
          offers no export: there is no finished reply to hand out, and with
          the failure row gone that icon would be all that is left at the
          bottom of the bubble. */}
      {isAssistant && !message.streaming && (
        <div className="message-action-buttons">
          {isAssistant && !message.error && (
            <button
              type="button"
              className="message-action-btn copy"
              onClick={() => void copyReply()}
              disabled={!hasReplyBody}
              title={t("chat.copyTitle")}
              aria-label={t("chat.copyTitle")}
            >
              <FontAwesomeIcon icon={faClone} />
            </button>
          )}
          {isAssistant && !message.error && (
            <button
              type="button"
              className="message-action-btn export"
              onClick={() => {
                // Building the document may re-render diagrams, so it is async;
                // the prose of the whole flow is exported in reading order.
                const roots = Array.from(
                  flowRef.current?.querySelectorAll<HTMLElement>(".message-content") ??
                    [],
                );
                void printableMessageHtml(roots, "")
                  .then((html) => exportAssistantMessagePdf(html, message.id))
                  .then((result) => {
                    if (result === "printed")
                      onNotice?.(t("app.pdfFallback"), "warning");
                  })
                  .catch((error) => {
                    console.error("Message export failed", error);
                    onNotice?.(t("app.pdfFailed", { error: String(error) }));
                  });
              }}
              disabled={!hasReplyBody}
              title={t("chat.exportTitle")}
            >
              <FontAwesomeIcon icon={faFileArrowDown} />
            </button>
          )}
          {hasSavableDrawings && (
            <button
              type="button"
              className="message-action-btn save-figures"
              onClick={() => {
                const root = flowRef.current;
                // A windowed body may still hold figure slots in blocks that
                // were never scrolled to; hydrating first runs the card
                // pass on them, so every figure of the flow is saved.
                if (!root) return;
                root
                  .querySelectorAll<HTMLElement>(".message-content")
                  .forEach((body) => hydrateAllBlocks(body));
                void saveAllFigures(root);
              }}
              title={t("figure.saveAll")}
            >
              <FontAwesomeIcon icon={faImages} />
            </button>
          )}
          {onDelete && dbId !== undefined && (
            <button
              type="button"
              className="message-action-btn delete"
              onClick={() => onDelete(message.id)}
              title={t("chat.deleteTitle")}
            >
              <FontAwesomeIcon icon={faTrash} />
            </button>
          )}
          {onFork && dbId !== undefined && (
            <button
              type="button"
              className="message-action-btn fork"
              onClick={() => onFork(message.id)}
              title={t("chat.forkTitle")}
            >
              <FontAwesomeIcon icon={faCodeBranch} />
            </button>
          )}
          {message.usage_meta && (
            <span className="message-usage-meta">
              {formatTurnMeta(message.usage_meta, t, locale)}
            </span>
          )}
        </div>
      )}
      {isUser && showRetry && (
        <div className="message-action-buttons">
          <button
            type="button"
            className="message-action-btn"
            onClick={onRetry}
            title={t("chat.retryTitle")}
          >
            <FontAwesomeIcon icon={faRotateRight} />
            {t("common.retry")}
          </button>
        </div>
      )}
      {preview && (
        <ImageLightbox
          image={preview}
          onClose={closeImagePreview}
          onReveal={(path) => {
            openWorkspaceTarget(path, "reveal").catch((error) => {
              onNotice?.(
                t("chat.filePathRevealFailed", { error: String(error) }),
                "warning",
              );
            });
          }}
        />
      )}
    </div>
  );
}

/**
 * One transcript row, memoised on shallow prop equality.
 *
 * A streamed token swaps the `messages` array but keeps every untouched row's
 * object identity (`prev.map` returns the same object for other ids), and the
 * callbacks handed down are stable across a turn — so the grown row is the
 * only one that re-renders. Without this the whole history is reconciled, and
 * every row's layout effects re-checked, once per token.
 */
export const ChatMessage = memo(ChatMessageRow);
