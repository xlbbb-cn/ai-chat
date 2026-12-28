import type {
  BackgroundTaskState,
  ChatInjection,
  EmbeddedRole,
  Message,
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
} from "react";
import { BackgroundTaskGroup } from "./BackgroundTaskGroup";
import { ToolCallGroup } from "./ToolCallGroup";
import { TodoList } from "./TodoList";
import { DotMatrix } from "./DotMatrix";
import { ImageLightbox, type PreviewImage } from "./ImageLightbox";
import { ReplyBody } from "./ReplyBody";
import { loadRowReasoning, loadRowToolCalls } from "../api";
import { parseStoredToolCalls } from "../historyRows";
import { exportHtmlAsPdf, type PdfExportResult } from "../utils/pdfExport";
import { saveAllFigures } from "../utils/figureCard";
import { inlineDiagramsForPrint } from "../utils/mermaidDiagrams";
import { mentionDisplayName } from "../composerFiles";
import { hydrateAllBlocks } from "../utils/replyWindow";
import { createWritingIndicator } from "../utils/messageStream";
import {
  buildTurnFlow,
  groupToolRounds,
  type ToolRound,
} from "../utils/turnFlow";
import { openWorkspaceTarget } from "../api";
import { takeGenerationStopped, useI18n } from "../i18n";
import type { ChatNoticeTone } from "./ChatNotice";
import {
  FontAwesomeIcon,
  faCircleInfo,
  faCodeBranch,
  faFileArrowDown,
  faFolderOpen,
  faChevronDown,
  faImages,
  faPenToSquare,
  faRobot,
  faRotateRight,
  faTrash,
  faWandMagicSparkles,
} from "../icons";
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
   * the model, not for the reader — and the reply states the same choices in
   * the strip above its thinking card. Every user row gets the props so its
   * bubble can hide them; only the newest assistant row prints the strip.
   */
  subWorkspace?: string;
  /**
   * The `+agent` roles embedded into this conversation — the snapshot its
   * first send froze. One bullet per role, in the same strip.
   */
  turnRoles?: EmbeddedRole[];
  /**
   * `/skill` names this turn invoked, read off the user message that asked for
   * it. Hidden in that bubble like the other directives and listed in the
   * reply's strip.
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

/** How many names a group prints before the rest fold into `+N`. */
const TURN_CONTEXT_MAX_VALUES = 3;

/**
 * What one turn runs with, as a single quiet line above its thinking card, in
 * the pickers' own glyphs and nothing else:
 *
 *     📁 project   🤖 代码审查员 · 架构师   ✨ code-plan
 *
 * The composer's `#folder` / `+agent` / `/skill` directives are hidden in the
 * user bubble, so the reply states the same choices once, in the pickers' own
 * glyphs and with no noun in front of the values: the glyph carries the group,
 * while the word behind it lives in the group's tooltip and in the visually
 * hidden label (`.message-turn-context-label`), so the line stays a run of the
 * turn's own choices. It used to stack a labelled row plus a bulleted `<ul>`
 * per group — up to six lines of list before every answer, repeated on every
 * reply even though `#` and `+` are frozen for the whole conversation. Past
 * `TURN_CONTEXT_MAX_VALUES` names a group folds into `+N` and the group's
 * tooltip carries the whole list.
 */
function TurnContextStrip({
  subWorkspace,
  roles,
  skills,
}: {
  subWorkspace?: string;
  roles: string[];
  skills: string[];
}) {
  const { t } = useI18n();
  const groups = [
    {
      key: "workspace",
      icon: faFolderOpen,
      label: t("chat.turnSubWorkspace"),
      values: subWorkspace ? [subWorkspace] : [],
    },
    { key: "roles", icon: faRobot, label: t("chat.turnRoles"), values: roles },
    {
      key: "skills",
      icon: faWandMagicSparkles,
      label: t("chat.turnSkills"),
      values: skills,
    },
  ].filter((group) => group.values.length > 0);
  if (groups.length === 0) return null;

  return (
    <div className="message-turn-context">
      {groups.map((group) => {
        const shown = group.values.slice(0, TURN_CONTEXT_MAX_VALUES);
        const rest = group.values.length - shown.length;
        const full = group.values.join(" · ");
        return (
          <span
            key={group.key}
            className="message-turn-context-group"
            title={`${group.label} ${full}`}
          >
            <span className="message-turn-context-mark" aria-hidden="true">
              <FontAwesomeIcon icon={group.icon} />
            </span>
            <span className="message-turn-context-label">{group.label}</span>
            <span className="message-turn-context-values">
              {shown.join(" · ")}
            </span>
            {rest > 0 && (
              <span className="message-turn-context-more">+{rest}</span>
            )}
          </span>
        );
      })}
    </div>
  );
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
function ThinkingBlock({
  text,
  peekSource,
  hasCard,
  streaming,
  hasAnswer,
  measuredMs,
  onRequestText,
}: {
  /** The trace text; "" while a transcript page has only its sidecar. */
  text: string;
  /** What the collapsed peek reads: the text, or the sidecar's tail window. */
  peekSource: string;
  /** The block exists from the sidecar alone, before any text is on this side. */
  hasCard: boolean;
  /** The turn is streaming right now. */
  streaming: boolean;
  /** The turn has produced body text: the thinking phase is over. */
  hasAnswer: boolean;
  /** Persisted `reasoning_ms` of a settled turn; null while live or unknown. */
  measuredMs: number | null;
  /** First open of a sidecar-only row: fetch the trace text. */
  onRequestText: () => void;
}) {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);

  // Collapsed-state peek: two lines with fixed jobs, taken from the tail of the
  // reasoning stream. The lead is the newest-but-one unit (the sentence that is
  // being concluded from), the detail the unit that follows it — the fragment
  // still arriving, or the consequence drawn from the lead. Only the tail is
  // scanned: the peek never shows anything older than its own two lines, and
  // re-splitting a whole long stream on every token would be quadratic.
  const reasoningPeek = useMemo(() => {
    const tailRaw =
      peekSource.length > 900
        ? peekSource.slice(-900)
        : peekSource;
    // Fenced code is noise in a glance: strip whole fences, and an unclosed one
    // (a block that is still streaming) runs to the end of the tail.
    const tail = tailRaw.replace(/```[\s\S]*?(?:```|$)/g, " ");
    const units = tail
      .split(/\n+/)
      .flatMap((line) => line.split(/(?<=[。．！？!?；;])\s*|(?<=\.)\s+/u))
      .map((unit) =>
        unit
          .replace(/^\s*(?:[-*•]|\d+[.)]|>|#+)\s+/, "")
          .replace(/__|[*`~]/g, "")
          .replace(/\s+/g, " ")
          .trim(),
      )
      .filter((unit) => unit.length > 1);
    if (units.length === 1 && units[0].length > 60) {
      // One long run-on sentence: break it at its last clause boundary so both
      // rows carry something — the shape punctuation would have given it.
      const runOn = units[0];
      const cut = Math.max(
        runOn.lastIndexOf("，"),
        runOn.lastIndexOf("："),
        runOn.lastIndexOf(","),
        runOn.lastIndexOf("、"),
      );
      if (cut > 20 && cut < runOn.length - 12) {
        return {
          lead: runOn.slice(0, cut).replace(/[，,、：:]$/, ""),
          detail: runOn.slice(cut + 1).trim(),
        };
      }
    }
    if (units.length === 0) return { lead: "", detail: "" };
    if (units.length === 1) return { lead: units[0], detail: "" };
    return { lead: units[units.length - 2], detail: units[units.length - 1] };
  }, [peekSource]);

  // Live reasoning clock, for the turn that is streaming right now. The
  // persisted measurement passed in as `measuredMs` takes over at turn end.
  const [reasoningElapsed, setReasoningElapsed] = useState<number | null>(null);
  const reasoningStartRef = useRef<number | null>(null);
  const hasReasoning = text.length > 0;
  useEffect(() => {
    if (!hasReasoning || !streaming || hasAnswer) return;
    if (reasoningStartRef.current === null) {
      reasoningStartRef.current = Date.now();
    }
    const tick = () => {
      const started = reasoningStartRef.current;
      if (started !== null) setReasoningElapsed(Date.now() - started);
    };
    tick();
    const id = window.setInterval(tick, 200);
    return () => window.clearInterval(id);
  }, [hasReasoning, streaming, hasAnswer]);
  const displayedReasoningMs = measuredMs ?? reasoningElapsed;
  const reasoningSeconds =
    displayedReasoningMs === null
      ? null
      : `${(displayedReasoningMs / 1000).toFixed(1)}s`;

  // Rendered only while the block is open.
  const renderedReasoningContent =
    open && text ? renderMarkdown(md, text) : "";

  if (!hasCard) return null;

  return (
          <details
            className={`message-reasoning${streaming ? " live" : ""}`}
            open={open}
            onToggle={(e) => {
              const nextOpen = (e.target as HTMLDetailsElement).open;
              setOpen(nextOpen);
              // First open of a row that only carried the sidecar: fetch the
              // trace text, once. A failure leaves the card empty rather than
              // pretending it was empty.
              if (nextOpen) onRequestText();
            }}
          >
            <summary className="message-reasoning-summary">
              <span className="message-reasoning-head">
                {/* The card's kind mark, before the title. It breathes while the
                    reasoning streams and freezes into a still lattice once the
                    card is only a record — same box either way. */}
                <DotMatrix
                  className="message-reasoning-mark"
                  size={14}
                  pattern="thinking"
                  density={0.62}
                  glow={0.7}
                  paused={!streaming}
                />
                <span className="message-reasoning-title">
                  {t("chat.thoughtProcess")}
                </span>
                {streaming && (
                  <span className="message-reasoning-state">
                    {t("chat.reasoningNow")}
                  </span>
                )}
                <span className="message-reasoning-meta">
                  {reasoningSeconds !== null && (
                    <span className="message-reasoning-time">
                      {reasoningSeconds}
                    </span>
                  )}
                  <span
                    className="message-reasoning-chevron"
                    aria-hidden="true"
                  >
                    <FontAwesomeIcon icon={faChevronDown} />
                  </span>
                </span>
              </span>
              {!open && reasoningPeek.lead && (
                <span className="reasoning-peek" aria-hidden="true">
                  <span className="reasoning-peek-line reasoning-peek-lead">
                    {reasoningPeek.lead}
                  </span>
                  <span className="reasoning-peek-line reasoning-peek-detail">
                    {reasoningPeek.detail || "\u00A0"}
                  </span>
                </span>
              )}
            </summary>
            {open && (
              <div
                className="message-reasoning-content"
                dangerouslySetInnerHTML={{ __html: renderedReasoningContent }}
              />
            )}
          </details>
  );
}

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
  backgroundTasks,
  backgroundWaiting,
  subWorkspace,
  turnRoles,
  turnSkills,
  sessionId,
  todoActive,
  todosEnabled = true,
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
  const [showActions, setShowActions] = useState(true);

  // Display text: collapse multimodal parts to their textual portion.
  const textContent = contentToText(message.content);
  // A user turn is literal: no markdown, and the inlined attachment bodies are
  // stripped (their bytes are already named by the `@mention` token).
  const userDisplayContent = isUser ? stripAttachedFileBlocks(textContent) : "";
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
  const [loadedReasoning, setLoadedReasoning] = useState<string | null>(null);
  // The call list a transcript page did not send (see `tool_calls_digest`).
  // The flow draws every call in place, so the real list is fetched on mount —
  // a digest stub carries no description and no anchor to place it by.
  const [loadedToolCalls, setLoadedToolCalls] = useState<ToolCallEntry[] | null>(null);
  useEffect(() => {
    if (!isAssistant || loadedToolCalls || !message.tool_calls_digest || !message.dbId) return;
    let cancelled = false;
    loadRowToolCalls(message.dbId)
      .then((raw) => {
        if (cancelled) return;
        const parsed = raw ? parseStoredToolCalls(raw) : undefined;
        if (parsed) setLoadedToolCalls(parsed);
      })
      .catch(() => {
        /* the reply still draws; only its calls stay hidden */
      });
    return () => {
      cancelled = true;
    };
  }, [isAssistant, loadedToolCalls, message.tool_calls_digest, message.dbId]);
  const reasoningContent = storedReasoning ?? loadedReasoning ?? "";
  const reasoningPeekSource =
    reasoningContent || (message.reasoning_peek ?? "");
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
  // its calls, next round's prose, … A digest page has no drawable calls until
  // the fetch above lands, so its flow is the prose alone until then.
  const flowCalls =
    loadedToolCalls ?? (message.tool_calls_digest ? undefined : message.tool_calls);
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

  // The thinking clock covers the thinking phase, not the whole turn: it stops
  // at the first answer token, which is exactly where the backend closes this
  // round's `reasoning_ms`. Without that it kept running through the tool
  // rounds and the answer, showing a number that then snapped back when the
  // turn settled.
  const hasAnswer =
    typeof message.content === "string"
      ? message.content.trim().length > 0
      : message.content.some(
          (part) => part.type === "text" && part.text.trim().length > 0,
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
  const requestReasoningText = useCallback(() => {
    if (storedReasoning || loadedReasoning !== null || !message.dbId) return;
    loadRowReasoning(message.dbId)
      .then((text) => setLoadedReasoning(text ?? ""))
      .catch(() => setLoadedReasoning(null));
  }, [storedReasoning, loadedReasoning, message.dbId]);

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

  // The `+agent` roles and `/skill` names this turn carries: the line above the
  // thinking card prints them grouped inline, never as sentences of commas.
  const turnRoleRows = turnRoles ?? [];
  const turnSkillRows = turnSkills ?? [];

  return (
    <div
      className={`chat-message-shell ${isUser ? "user" : "assistant"}`}
      onMouseEnter={() => setShowActions(true)}
      // onMouseLeave={() => setShowActions(false)}
    >
      <div className={`chat-message ${isUser ? "user" : "assistant"}`}>
        {/* <div className="message-role">{isUser ? "You" : "Assistant"}</div> */}

        {/* What this turn runs with: the `#` sub-workspace the conversation
            is pinned to, the `+agent` roles embedded into it and the `/skill`
            names the question invoked. One quiet line above the thinking card
            — the tokens themselves are hidden in the user bubble — on the
            card's own text axis, so its marks stack under the card's mark. */}
        {isAssistant && (
          <TurnContextStrip
            subWorkspace={subWorkspace}
            roles={turnRoleRows.map((role) => role.name || role.id)}
            skills={turnSkillRows}
          />
        )}

        {isUser ? (
          <ReplyBody
            scope={String(message.id)}
            text={userDisplayContent}
            streaming={false}
            plain
            subWorkspace={subWorkspace}
            directiveAgents={directiveAgentTokens}
            skills={turnSkills}
            onOpenImage={openImagePreview}
            onNotice={onNotice}
          />
        ) : (
          /* The assistant turn is a flow, not a stack of cards: its thinking,
             its plan, each tool round and each stretch of prose sit in one
             column, in the order they happened (`utils/turnFlow.ts`). Nothing
             here draws a box — a hairline and whitespace separate the steps. */
          <div className="message-flow" ref={flowRef}>
            {hasThinkingCard && (
              <ThinkingBlock
                text={reasoningContent}
                peekSource={reasoningPeekSource}
                hasCard={hasThinkingCard}
                streaming={Boolean(message.streaming)}
                hasAnswer={hasAnswer}
                measuredMs={measuredReasoningMs}
                onRequestText={requestReasoningText}
              />
            )}
            {/* The plan sits after the thinking and before the first step;
                only the newest assistant row mirrors the session's list. */}
            {todoActive && (
              <TodoList
                sessionId={sessionId}
                active={todoActive}
                todosEnabled={todosEnabled}
              />
            )}
            {flowView.map((item) =>
              item.kind === "text" ? (
                <ReplyBody
                  key={`${message.id}:${item.key}`}
                  scope={`${message.id}:${item.key}`}
                  text={item.text}
                  streaming={replyStreaming && item.key === liveTextKey}
                  onOpenImage={openImagePreview}
                  onNotice={onNotice}
                  onDrawings={reportDrawings}
                />
              ) : (
                <ToolCallGroup
                  key={item.key}
                  toolCalls={item.round.entries}
                  onCancelBackground={onCancelBackground}
                  onInspect={onInspectToolCall ? handleInspectToolCall : undefined}
                  inspectedCallId={inspectedToolCallId}
                />
              ),
            )}
            {/* The pen is always the last thing the body shows while the turn
                streams: a live prose body carries it inline, and between
                rounds it waits here, under the newest tool rows. */}
            {showWritingTail && <FlowWritingTail />}
            {/* Background work is live status, not a step in the past: it
                closes the flow at the live edge, so it never jumps up into
                prose the reader has already scrolled past. */}
            {backgroundTasks !== undefined && (
              <BackgroundTaskGroup
                tasks={backgroundTasks}
                waiting={backgroundWaiting ?? 0}
                sessionId={sessionId}
                onCancelTask={onCancelBackground}
              />
            )}
          </div>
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
      {isAssistant && showActions && !message.streaming && (
        <div className="message-action-buttons">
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
