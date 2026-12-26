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
import { loadRowReasoning, loadRowToolCalls } from "../api";
import { parseStoredToolCalls } from "../historyRows";
import { exportHtmlAsPdf, type PdfExportResult } from "../utils/pdfExport";
import { extractFigures, type FigureSpec } from "../utils/figures";
import {
  deferMessageFigureDisposal,
  mountFigures,
  retainMessageFigures,
  saveAllFigures,
} from "../utils/figureCard";
import {
  extractDiagrams,
  inlineDiagramsForPrint,
  mountDiagrams,
  type DiagramSpec,
} from "../utils/mermaidDiagrams";
import { mentionDisplayName } from "../composerFiles";
import { splitBubbles } from "../bubbles";
import {
  writeReplyBlocks,
  writtenReplyBlocks,
  type MountedBubble,
} from "../utils/replyBlocks";
import {
  hydrateAllBlocks,
  releaseReplyWindow,
  writeReplyWindowed,
} from "../utils/replyWindow";
import { openWorkspaceTarget } from "../api";
// `t` (module-level) is used by the markdown-it renderer rules, which run
// outside the React tree; the hook keeps the component re-rendering on change.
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
  useKatexReady,
  renderMarkdown,
  renderPlainText,
  renderMarkdownBlocksSafe,
  stripAttachedFileBlocks,
  contentToText,
  splitSystemNotes,
  extractEmbeddedThoughtProcess,
  formatInjectionTime,
  formatTurnMeta,
} from "../utils/messageMarkdown";
import {
  highlightFileMentions,
  highlightPathRefs,
  highlightFilePaths,
  hydrateLocalImages,
  hideComposerDirectives,
} from "../utils/messageHighlights";
import {
  useStreamedText,
  createWritingIndicator,
  writingTailHost,
  STREAM_ANIMATED_CHARS,
  STREAM_CHAR_FADE_MS,
  STREAM_CHAR_SPREAD_MS,
  STREAM_CHAR_STAGGER_MS,
  STREAM_CHAR_SPAN_LIMIT,
  WRITING_LOOP_MS,
} from "../utils/messageStream";

import { writeText as tauriWriteText } from "@tauri-apps/plugin-clipboard-manager";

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
async function printableMessageHtml(
  root: HTMLElement | null,
  fallback: string,
): Promise<string> {
  if (!root) return fallback;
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
  return clone.innerHTML;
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

/** Length of the text from `node` to the end of `root`, in tree order. */
function textFrom(node: Node, root: HTMLElement): number {
  let total = 0;
  for (let start: Node | null = node; start; start = start.parentNode) {
    for (let sibling: Node | null = start; sibling; sibling = sibling.nextSibling) {
      total += sibling.textContent?.length ?? 0;
    }
    if (start.parentNode === root || start.parentNode === null) break;
  }
  return total;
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
  // Notes *about* this turn rather than model output, lifted out of the reply
  // so they render as one footnote card at the end of the turn instead of
  // interrupting the prose:
  //  - `[System] …` paragraphs the backend injected (context compression,
  //    output-token continuation, todo suspension);
  //  - the stop marker the app itself appends when the user presses Stop
  //    (`App.tsx`, `backgroundTurns.ts`), which is UI-only and removed from the
  //    model context on replay.
  // Only a reply is parsed: what the user typed stays literal.
  const noteSplit = useMemo(() => {
    if (!isAssistant) return null;
    const stopped = takeGenerationStopped(textContent);
    const split = splitSystemNotes(stopped.body);
    return { body: split.body, notes: split.notes, stopped: stopped.stopped };
  }, [isAssistant, textContent]);
  const systemNotes = noteSplit?.notes ?? [];
  // A stopped turn with no text at all was persisted without the marker (there
  // is no content to carry it), so the turn's own status is the second signal.
  const turnStopped =
    isAssistant &&
    (Boolean(noteSplit?.stopped) || message.status === "stopped");
  // The app lost this turn's terminal event and settled the row itself, or the
  // process went away mid-answer. Neither is the user pressing Stop, so the
  // reply must not claim it was stopped — it reads as interrupted.
  const turnInterrupted = isAssistant && message.status === "interrupted";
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
  const displayContent = isUser
    ? stripAttachedFileBlocks(textContent)
    : (noteSplit?.body ?? textContent);
  const embeddedThought = extractEmbeddedThoughtProcess(displayContent);
  // A transcript page hands over the *sidecar* of a thinking block — its size
  // and the tail window the peek reads — instead of the text, which is the
  // largest payload a turn stores (see `db::archive` in the Rust side). The body
  // is fetched the first time the card is opened, by row id.
  // `embeddedThought.reasoningContent` is "" — not nullish — when the text
  // embeds no `<details>` block. An empty string therefore has to count as
  // "no body on this side too": with `??` it short-circuits and the body the
  // card fetched by row id could never render.
  const storedReasoning =
    message.reasoning_content || embeddedThought.reasoningContent || null;
  const [loadedReasoning, setLoadedReasoning] = useState<string | null>(null);
  // The call list a page did not send (see `tool_calls_digest`): fetched once,
  // the first time the group is opened, and never for a live turn — that one
  // already holds the list it is drawing.
  const [loadedToolCalls, setLoadedToolCalls] = useState<ToolCallEntry[] | null>(null);
  const toolCalls = loadedToolCalls ?? message.tool_calls;
  const reasoningContent = storedReasoning ?? loadedReasoning ?? "";
  const reasoningPeekSource =
    reasoningContent || (message.reasoning_peek ?? "");
  // The card exists from the sidecar alone, before a single character of the
  // trace is on this side.
  const hasThinkingCard =
    Boolean(storedReasoning) || (message.reasoning_chars ?? 0) > 0;
  const mainContent = message.reasoning_content
    ? displayContent
    : embeddedThought.mainContent;
  // The reply body is throttled while it streams: see `useStreamedText`.
  const streamedMainContent = useStreamedText(
    mainContent,
    isAssistant && Boolean(message.streaming),
  );
  // Raw HTML stays off, so a figure is cut out of the reply *before* markdown-it
  // runs and leaves a slot token behind (`extractFigures`); `mountFigures`
  // turns each token into a real, sanitised card once the subtree is written.
  // Only a reply draws: what the user typed stays literal, so a pasted `svg`
  // snippet in the composer is still code.
  const replyStreaming = isAssistant && Boolean(message.streaming);
  const katexReady = useKatexReady();
  const rendered = useMemo<{
    /** Per bubble, the html of each of its top-level blocks (`utils/replyBlocks.ts`). */
    blocks: string[][] | null;
    html: string;
    figures: FigureSpec[];
    diagrams: DiagramSpec[];
  }>(() => {
    // The user's own text is rendered literally: no markdown rules at all, so
    // a typed `**bold**` or `![a](b)` stays those characters. It is written in
    // one piece: a user turn never streams, so there is nothing to patch.
    if (!isAssistant) {
      return {
        blocks: null,
        html: renderPlainText(streamedMainContent),
        figures: [],
        diagrams: [],
      };
    }
    // One reply, several bubbles (`src/bubbles.ts`): a person sends a line, then
    // another. Each block runs the whole figure → diagram → markdown pipeline on
    // its own, and the wrapper div is the only markup this file adds — the
    // stylesheet spaces two consecutive bubbles. A reply without the marker
    // yields exactly one block, so the ordinary case is unchanged.
    //
    // The markdown is rendered per *top-level block* rather than per bubble:
    // while a reply streams only its last block can change (markdown is line
    // oriented), so the body can be repainted a node at a time instead of being
    // rewritten whole — see `utils/replyBlocks.ts`. Joining the blocks is
    // byte-identical to one whole-pass render; `.data/scripts/blocks-probe.ps1`
    // checks that across every construct this transcript draws.
    const figures: FigureSpec[] = [];
    const diagrams: DiagramSpec[] = [];
    const blocks = splitBubbles(streamedMainContent).map((block) => {
      const extracted = extractFigures(block, { streaming: replyStreaming });
      // Mermaid runs second: an ordinary fence survives `extractFigures`
      // verbatim, so both kinds of drawing can share one reply.
      const drawn = extractDiagrams(extracted.markdown, {
        streaming: replyStreaming,
      });
      figures.push(...extracted.figures);
      diagrams.push(...drawn.diagrams);
      return renderMarkdownBlocksSafe(drawn.markdown);
    });
    const html = blocks
      .map((bubble) => `<div class="reply-bubble">${bubble.join("")}</div>`)
      .join("");
    return { blocks, html, figures, diagrams };
    // `katexReady` re-renders math that fell back to raw text while the module
    // was still loading.
  }, [streamedMainContent, replyStreaming, isAssistant, katexReady]);
  const renderedBlocks = rendered.blocks;
  const renderedMainContent = rendered.html;
  const figures = rendered.figures;
  const diagrams = rendered.diagrams;
  const [reasoningOpen, setReasoningOpen] = useState(false);

  // Rendered only while the card is open. A closed `<details>` keeps its
  // children mounted, so an eager `renderMarkdown` of every stored trace put the
  // whole block into the DOM as invisible nodes — the single largest node count
  // a stored turn contributes to a loaded conversation.
  const renderedReasoningContent =
    reasoningOpen && reasoningContent ? renderMarkdown(md, reasoningContent) : "";

  // Collapsed-state peek: two lines with fixed jobs, taken from the tail of the
  // reasoning stream. The lead is the newest-but-one unit (the sentence that is
  // being concluded from), the detail the unit that follows it — the fragment
  // still arriving, or the consequence drawn from the lead. Only the tail is
  // scanned: the peek never shows anything older than its own two lines, and
  // re-splitting a whole long stream on every token would be quadratic.
  const reasoningPeek = useMemo(() => {
    const tailRaw =
      reasoningPeekSource.length > 900
        ? reasoningPeekSource.slice(-900)
        : reasoningPeekSource;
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
  }, [reasoningPeekSource]);

  // Live reasoning clock, for the turn that is streaming right now. The
  // persisted measurement below takes over the moment the turn ends.
  const [reasoningElapsed, setReasoningElapsed] = useState<number | null>(null);
  const reasoningStartRef = useRef<number | null>(null);
  const hasReasoning = reasoningContent.length > 0;
  // The clock covers the thinking phase, not the whole turn: it stops at the
  // first answer token, which is exactly where the backend closes this round's
  // `reasoning_ms`. Without that it kept running through the tool rounds and the
  // answer, showing a number that then snapped back when the turn settled.
  const hasAnswer =
    typeof message.content === "string"
      ? message.content.trim().length > 0
      : message.content.some(
          (part) => part.type === "text" && part.text.trim().length > 0,
        );
  useEffect(() => {
    if (!hasReasoning || !message.streaming || hasAnswer) return;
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
  }, [hasReasoning, message.streaming, hasAnswer]);
  // Once the turn is over the persisted measurement wins: `reasoning_ms` is the
  // backend's per-request thinking phase, summed over the turn and stored in the
  // row's `usage_meta` (`chat-usage` → `settleTurnStats`), so a reloaded
  // conversation prints the same number the live card printed. While the turn
  // streams that field does not exist yet and the local clock runs instead.
  const measuredReasoningMs =
    !message.streaming && message.usage_meta?.reasoning_ms != null
      ? message.usage_meta.reasoning_ms
      : null;
  const displayedReasoningMs = measuredReasoningMs ?? reasoningElapsed;
  const reasoningSeconds =
    displayedReasoningMs === null
      ? null
      : `${(displayedReasoningMs / 1000).toFixed(1)}s`;

  // Live reply rendering happens outside React: the markdown subtree is
  // written imperatively only when the rendered HTML changes, and the pen is
  // re-attached after every commit (the parent re-renders on every token,
  // which would otherwise wipe the imperatively added indicator). The text
  // diff below is a no-op when nothing visibly changed.
  //
  // Deliberately no dependency array: the check runs after every commit so the
  // pen is back before paint, even when the HTML itself did not change.
  const contentRef = useRef<HTMLDivElement>(null);
  /** The picture the full-window viewer is showing, if any. */
  const [preview, setPreview] = useState<PreviewImage | null>(null);
  /** The `<img>` the viewer was opened from: focus goes back there on close. */
  const previewTriggerRef = useRef<HTMLImageElement | null>(null);
  const streamedTextRef = useRef("");
  const renderedHtmlRef = useRef("");
  /** What is in the body right now, so a flush can patch only the tail. */
  const mountedBlocksRef = useRef<MountedBubble[]>([]);
  /** The streaming flag the mounted cards were built with (see the rebuild below). */
  const mountedStreamingRef = useRef(false);
  const appliedDirectivesRef = useRef("");
  const writingPenRef = useRef<HTMLSpanElement | null>(null);
  const writingStartRef = useRef(0);
  // Per-character reveal schedule. `starts[i]` is the absolute time at which
  // character `base + i` of the rendered text begins to fade in. It outlives
  // the innerHTML rebuild: a character still fading when the next commit
  // replaces the subtree is re-wrapped with a negative animation delay, which
  // resumes it at the frame it had reached instead of snapping to full opacity.
  const streamRevealRef = useRef<{ base: number; starts: number[] }>({
    base: 0,
    starts: [],
  });
  // The top-level blocks the last write of the body put in the document. The
  // passes that follow a write — path highlighting in the same effect, the
  // reveal spans in the next — visit these and not the whole body.
  const writtenBlocksRef = useRef<HTMLElement[]>([]);
  useEffect(() => {
    const messageId = String(message.id);
    retainMessageFigures(messageId);
    return () => deferMessageFigureDisposal(messageId);
  }, [message.id]);

  // A windowed body (`utils/replyWindow.ts`) keeps an observer over its cells.
  // The container is captured on mount because React detaches `contentRef`
  // before an unmount cleanup runs.
  useEffect(() => {
    const el = contentRef.current;
    if (!el) return;
    return () => releaseReplyWindow(el);
  }, []);

  useLayoutEffect(() => {
    const el = contentRef.current;
    if (!el) return;

    // The markdown subtree is owned imperatively (the JSX renders this div
    // empty), so React never touches it. Tokens still arrive faster than the
    // visible flush, and each rebuild destroys the reveal spans mid-fade, so
    // the HTML is replaced only when it actually changed; the schedule below
    // re-wraps whatever was still fading.
    const htmlChanged = renderedHtmlRef.current !== renderedMainContent;
    // A reply that just stopped streaming is rebuilt once more even when its
    // text did not change: a dynamic figure is a frame element, Chromium reloads
    // a re-inserted frame, so it waits for the commit nothing follows instead of
    // restarting on every token. Its slots only exist in a freshly written tree.
    const streamingChanged = mountedStreamingRef.current !== replyStreaming;

    // The passes a freshly written reply block always gets. They take the
    // scope to read: the blocks a streamed flush just wrote, or — for a
    // windowed settled reply (`utils/replyWindow.ts`) — the one block that was
    // just hydrated. A figure slot lives inside the block's own html, so the
    // card passes find it on the holder exactly as they would on a whole body;
    // the card caches are keyed per message, so a pass over a block whose card
    // is already up re-inserts the same canvas instead of rebuilding it.
    const runBlockPasses = (scopes: HTMLElement[]) => {
      if (scopes.length === 0) return;
      // A figure card is cached by its source hash, so the rebuild a streamed
      // token causes re-inserts the same canvas — the orbit angle a user just
      // dragged is not reset on every token. A card that fails to mount (a
      // three.js chunk that did not load, a malformed spec) must not cost the
      // whole message: the text is already painted, so the slot stays empty.
      try {
        mountFigures(el, figures, {
          messageId: String(message.id),
          streaming: replyStreaming,
        });
      } catch (error) {
        console.error("Figure card failed to mount", error);
      }
      // Mermaid renders asynchronously, so the card is placed here and paints
      // itself when its chunk has loaded and the SVG is ready.
      try {
        mountDiagrams(el, diagrams, { messageId: String(message.id) });
      } catch (error) {
        console.error("Diagram card failed to mount", error);
      }
      if (isUser) return;
      // A reply body is repainted on every streamed token, so the path pass
      // runs with the rebuild: a freshly written tree carries no spans yet.
      // It reads the blocks just written; a kept block was visited when it was
      // written, and its text cannot change after that.
      try {
        highlightFilePaths(el, scopes);
      } catch (error) {
        console.error("File path highlighting failed", error);
      }
      // A local image placeholder needs the sandbox: one invoke per file,
      // cached so a streamed rebuild never re-reads it.
      try {
        hydrateLocalImages(el, scopes);
      } catch (error) {
        console.error("Local image hydration failed", error);
      }
    };
    if (htmlChanged || streamingChanged) {
      const mountedBefore = mountedBlocksRef.current;
      // The body is written a block at a time while a reply streams: only the
      // tail block can change, so completed blocks keep their nodes — a text
      // selection inside one survives the next token, and a mounted figure card
      // is never swapped back in (an `iframe` card would reload its document).
      // A settle repaints everything instead, because a dynamic figure draws
      // differently once the turn is over.
      if (renderedBlocks && streamingChanged) {
        // A settled reply is windowed (`utils/replyWindow.ts`): a long body
        // writes a slot per block and hydrates the blocks near the viewport,
        // so mounting a history of long replies no longer builds every fence,
        // formula and figure in one frame. The passes a freshly written block
        // gets are handed to the window as a callback and run on each block
        // as it is hydrated.
        mountedBlocksRef.current = writeReplyWindowed(
          el,
          renderedBlocks,
          runBlockPasses,
        );
      } else if (renderedBlocks) {
        mountedBlocksRef.current = writeReplyBlocks(
          el,
          renderedBlocks,
          mountedBlocksRef.current,
        );
      } else {
        // A user turn is written once and never patched.
        el.innerHTML = renderedMainContent;
        mountedBlocksRef.current = [];
      }
      renderedHtmlRef.current = renderedMainContent;
      mountedStreamingRef.current = replyStreaming;
      // What this write put in the document, and the scope of the passes
      // below. A reply body is repainted on every streamed token, and a pass
      // over all of it grows with the reply: by 30k characters the path pass
      // cost as much as the write itself. Only the blocks just written can
      // carry markup the passes have not seen yet.
      writtenBlocksRef.current =
        mountedBefore === mountedBlocksRef.current
          ? []
          : writtenReplyBlocks(mountedBefore, mountedBlocksRef.current);
      const fresh: HTMLElement[] =
        writtenBlocksRef.current.length > 0 ? writtenBlocksRef.current : [el];
      runBlockPasses(fresh);
      // The user's body never changes, so this runs once per turn.
      if (isUser) {
        try {
          highlightFileMentions(el);
          // Legacy `&path` references, written before the `&`/`@` merge.
          highlightPathRefs(el);
        } catch (error) {
          console.error("Mention highlighting failed", error);
        }
        // A freshly painted body carries no hidden directive spans yet.
        appliedDirectivesRef.current = "";
      }
    }

    // The composer's directives are instructions to the model, not prose: the
    // bubble hides `#folder`, `+token` and `/name`, and the reply states the
    // same choices in the strip above its thinking card. The key guards the
    // walk so it runs once per directive set — a restored history paints its
    // bubbles before the session's folder and roles have been fetched.
    if (isUser) {
      const key = [
        subWorkspace ?? "",
        ...directiveAgentTokens,
        ...(turnSkills ?? []),
      ].join("\n");
      if (key !== appliedDirectivesRef.current) {
        hideComposerDirectives(el, {
          subWorkspace,
          agentTokens: directiveAgentTokens,
          skills: turnSkills,
        });
        appliedDirectivesRef.current = key;
      }
    }

    // Pen: visible for the whole live turn, pinned to the typewriter's tail.
    if (!isAssistant || !message.streaming) {
      writingPenRef.current?.remove();
      writingPenRef.current = null;
      writingStartRef.current = 0;
    } else {
      let pen = writingPenRef.current;
      if (!pen) {
        pen = createWritingIndicator();
        writingPenRef.current = pen;
        writingStartRef.current = performance.now();
      }
      const host = writingTailHost(el);
      if (pen.parentNode !== host) host.appendChild(pen);
      // The pen is re-attached after every innerHTML rebuild; a negative delay
      // keeps the nib/ink loop where it was instead of restarting at zero.
      const phase =
        (performance.now() - writingStartRef.current) % WRITING_LOOP_MS;
      pen.style.setProperty("--writing-delay", `-${Math.round(phase)}ms`);
    }

    if (!message.streaming) {
      // A settled row has no reveal schedule to keep, and reading the whole
      // body's text here would walk every node of a long reply on each commit —
      // on a session switch that is every row of the transcript at once. The
      // next stream starts from zero (`previous` is empty).
      streamRevealRef.current.base = 0;
      streamRevealRef.current.starts.length = 0;
      streamedTextRef.current = "";
      return;
    }
    if (!htmlChanged) return;

    const current = el.textContent ?? "";
    const previous = streamedTextRef.current;
    streamedTextRef.current = current;
    if (current.length === 0) return;

    // Longest shared prefix and suffix. The prefix is the text that only grew
    // (usually an append); the suffix matters when markdown syntax closes and
    // removes characters from the middle (`**bold**` losing its asterisks) —
    // everything after that marker is unchanged and must not fade again.
    let prefix = 0;
    const shared = Math.min(previous.length, current.length);
    while (
      prefix < shared &&
      previous.charCodeAt(prefix) === current.charCodeAt(prefix)
    ) {
      prefix += 1;
    }
    // Cap a large rewrite so it never re-fades a whole long reply at once.
    prefix = Math.min(
      previous.length,
      Math.max(prefix, current.length - STREAM_ANIMATED_CHARS),
    );
    if (prefix > 0) {
      // Never start a run in the middle of a surrogate pair (emoji).
      const before = current.charCodeAt(prefix - 1);
      const after = current.charCodeAt(prefix);
      if (
        before >= 0xd800 &&
        before <= 0xdbff &&
        after >= 0xdc00 &&
        after <= 0xdfff
      ) {
        prefix -= 1;
      }
    }

    let suffix = 0;
    const suffixLimit = Math.min(previous.length, current.length) - prefix;
    while (
      suffix < suffixLimit &&
      previous.charCodeAt(previous.length - 1 - suffix) ===
        current.charCodeAt(current.length - 1 - suffix)
    ) {
      suffix += 1;
    }
    const suffixStart = current.length - suffix;

    const now = performance.now();
    const schedule = streamRevealRef.current;
    const oldBase = schedule.base;
    const oldStarts = schedule.starts;
    const visibleAt = now - STREAM_CHAR_FADE_MS - 1;

    // Only the tail is animated; older text is already visible and never needs
    // a wrapper. The window also bounds the schedule array's size.
    let windowStart = Math.max(0, current.length - STREAM_ANIMATED_CHARS);
    if (windowStart > 0) {
      // Never begin the window in the middle of a surrogate pair (emoji).
      const before = current.charCodeAt(windowStart - 1);
      const after = current.charCodeAt(windowStart);
      if (
        before >= 0xd800 &&
        before <= 0xdbff &&
        after >= 0xdc00 &&
        after <= 0xdfff
      ) {
        windowStart -= 1;
      }
    }
    const starts = new Array<number>(current.length - windowStart).fill(
      visibleAt,
    );

    // Shared prefix: keep every start that is still inside the window.
    for (let index = windowStart; index < prefix; index += 1) {
      const oldOffset = index - oldBase;
      if (oldOffset >= 0 && oldOffset < oldStarts.length) {
        starts[index - windowStart] = oldStarts[oldOffset];
      }
    }

    // Shared suffix: characters that already existed keep their original
    // start (or stay visible), even though the middle before them changed.
    const suffixStartOld = previous.length - suffix;
    for (
      let index = Math.max(suffixStart, windowStart);
      index < current.length;
      index += 1
    ) {
      const oldOffset = suffixStartOld + (index - suffixStart) - oldBase;
      if (oldOffset >= 0 && oldOffset < oldStarts.length) {
        starts[index - windowStart] = oldStarts[oldOffset];
      }
    }

    // The rewritten/new middle gets fresh starts. A small commit gets the full
    // stagger (a visible character-by-character cascade); a burst compresses
    // its delay and groups adjacent characters so it still lands inside the
    // spread.
    const middleFrom = Math.max(prefix, windowStart);
    const middleCount = Math.max(0, suffixStart - middleFrom);
    let groupSize = 1;
    if (middleCount > 0) {
      groupSize = Math.max(1, Math.ceil(middleCount / STREAM_CHAR_SPAN_LIMIT));
      const groups = Math.ceil(middleCount / groupSize);
      const step =
        groups > 1
          ? Math.min(
              STREAM_CHAR_STAGGER_MS,
              STREAM_CHAR_SPREAD_MS / (groups - 1),
            )
          : 0;
      let offset = 0;
      let group = 0;
      while (offset < middleCount) {
        let end = Math.min(offset + groupSize, middleCount);
        if (end < middleCount) {
          // A run must not end between a high and a low surrogate.
          const before = current.charCodeAt(middleFrom + end - 1);
          const after = current.charCodeAt(middleFrom + end);
          if (
            before >= 0xd800 &&
            before <= 0xdbff &&
            after >= 0xdc00 &&
            after <= 0xdfff
          ) {
            end += 1;
          }
        }
        if (end <= offset) end = Math.min(offset + 2, middleCount);
        const startedAt = now + group * step;
        for (let index = offset; index < end; index += 1) {
          starts[middleFrom - windowStart + index] = startedAt;
        }
        offset = end;
        group += 1;
      }
    }

    // Forget characters whose fade has already finished; they are plain visible
    // text now and never need a wrapper again.
    const firstActive = starts.findIndex(
      (startedAt) => startedAt + STREAM_CHAR_FADE_MS > now,
    );
    if (firstActive === -1) {
      schedule.base = current.length;
      schedule.starts.length = 0;
      return;
    }
    schedule.base = windowStart + firstActive;
    schedule.starts = starts.slice(firstActive);

    let activeFrom = schedule.base;
    if (activeFrom > 0 && activeFrom < current.length) {
      // Do not let the split point fall between a high and a low surrogate.
      const before = current.charCodeAt(activeFrom - 1);
      const after = current.charCodeAt(activeFrom);
      if (
        before >= 0xd800 &&
        before <= 0xdbff &&
        after >= 0xdc00 &&
        after <= 0xdfff
      ) {
        schedule.base = activeFrom - 1;
        schedule.starts.unshift(schedule.starts[0]);
        activeFrom = schedule.base;
      }
    }
    if (activeFrom >= current.length) return;

    // The nodes are collected from the blocks the last write put in the
    // document, not from the whole body: the characters still fading are the
    // newest ones, and they sit in those blocks (a kept block keeps the spans
    // it was given when it was written). The offset of the first written block
    // is the text before it — the whole text minus the text from there to the
    // end — so finding it costs no walk over the kept blocks either. Should an
    // active character ever lie before them, the whole body is walked as
    // before; the reveal is then only slower, never wrong.
    const written = writtenBlocksRef.current;
    let scopes: Node[] = [el];
    let offset = 0;
    if (written.length > 0) {
      const firstStart = current.length - textFrom(written[0], el);
      if (firstStart >= 0 && firstStart <= activeFrom) {
        scopes = written;
        offset = firstStart;
      }
    }
    const textNodes: Array<{ node: Text; start: number }> = [];
    for (const scope of scopes) {
      const walker = document.createTreeWalker(scope, NodeFilter.SHOW_TEXT);
      while (walker.nextNode()) {
        const node = walker.currentNode as Text;
        textNodes.push({ node, start: offset });
        offset += node.data.length;
      }
    }

    for (const { node, start } of textNodes) {
      if (start + node.data.length <= activeFrom) continue;
      if (!node.data.trim()) continue;
      // Code, formulas and controls already carry their own markup; a wrapper
      // there would fight highlight.js / KaTeX or animate a button label.
      if (
        node.parentElement?.closest(
          "pre, svg, math, annotation, button, a, .katex, .chat-figure",
        )
      )
        continue;

      let tail = node;
      let tailStart = start;
      if (start < activeFrom) {
        tail = node.splitText(activeFrom - start);
        tailStart = activeFrom;
      }
      const parent = tail.parentNode;
      if (!parent) continue;

      const text = tail.data;
      const fragment = document.createDocumentFragment();
      let local = 0;
      while (local < text.length) {
        let end = Math.min(local + groupSize, text.length);
        // Extend a run that would otherwise end between a high and a low
        // surrogate, so an emoji never fades in two pieces.
        if (end < text.length) {
          const before = text.charCodeAt(end - 1);
          const after = text.charCodeAt(end);
          if (
            before >= 0xd800 &&
            before <= 0xdbff &&
            after >= 0xdc00 &&
            after <= 0xdfff
          ) {
            end += 1;
          }
        }
        if (end <= local) end = Math.min(local + 2, text.length);

        const startedAt = schedule.starts[tailStart + local - schedule.base];
        const char = document.createElement("span");
        char.className = "stream-char";
        // Negative delays resume a fade that the previous DOM had already
        // started; positive ones hold a character back until its turn.
        char.style.animationDelay = `${Math.round(startedAt - now)}ms`;
        char.textContent = text.slice(local, end);
        fragment.appendChild(char);
        local = end;
      }
      parent.replaceChild(fragment, tail);
    }
  });

  /**
   * Open the full-window viewer on a picture in this message.
   *
   * A local image is a 1×1 placeholder until the sandbox answers
   * (`hydrateLocalImages` marks the element once its data URL is in place), so
   * an unmarked one is refused — opening it would show a transparent pixel.
   * Everything else the body shows is already loadable, and the viewer is
   * handed the same src: the picture is never read twice.
   */
  const openImagePreview = (img: HTMLImageElement) => {
    const local = img.dataset.localSrc ?? "";
    if (local && img.dataset.hydrated !== "1") return;
    const src = img.currentSrc || img.src;
    if (!src) return;
    previewTriggerRef.current = img;
    setPreview({ src, alt: img.alt || local, local: local || undefined });
  };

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

        {hasThinkingCard && (
          <details
            className={`message-reasoning${message.streaming ? " live" : ""}`}
            open={reasoningOpen}
            onToggle={(e) => {
              const open = (e.target as HTMLDetailsElement).open;
              setReasoningOpen(open);
              // First open of a row that only carried the sidecar: fetch the
              // text, once. A failure leaves the card empty rather than
              // pretending the trace was empty.
              if (
                open &&
                !storedReasoning &&
                loadedReasoning === null &&
                message.dbId
              ) {
                loadRowReasoning(message.dbId)
                  .then((text) => setLoadedReasoning(text ?? ""))
                  .catch(() => setLoadedReasoning(null));
              }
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
                  paused={!message.streaming}
                />
                <span className="message-reasoning-title">
                  {t("chat.thoughtProcess")}
                </span>
                {message.streaming && (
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
              {!reasoningOpen && reasoningPeek.lead && (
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
            {reasoningOpen && (
              <div
                className="message-reasoning-content"
                dangerouslySetInnerHTML={{ __html: renderedReasoningContent }}
              />
            )}
          </details>
        )}
        {isAssistant && (
          <ToolCallGroup
            toolCalls={toolCalls}
            onCancelBackground={onCancelBackground}
            onInspect={onInspectToolCall ? handleInspectToolCall : undefined}
            inspectedCallId={inspectedToolCallId}
            onOpen={() => {
              // A page hands over the digest only — what the closed card draws.
              // The list itself arrives here, once, and replaces the stubs.
              if (loadedToolCalls || !message.tool_calls_digest || !message.dbId) return;
              loadRowToolCalls(message.dbId)
                .then((raw) => {
                  const parsed = raw ? parseStoredToolCalls(raw) : undefined;
                  if (parsed) setLoadedToolCalls(parsed);
                })
                .catch(() => {
                  /* the digest still draws the closed card and its counts */
                });
            }}
          />
        )}
        {isAssistant && backgroundTasks !== undefined && (
          <BackgroundTaskGroup
            tasks={backgroundTasks}
            waiting={backgroundWaiting ?? 0}
            sessionId={sessionId}
            onCancelTask={onCancelBackground}
          />
        )}
        {isAssistant && (
          <TodoList
            sessionId={sessionId}
            active={todoActive}
            todosEnabled={todosEnabled}
          />
        )}

        <div
          className="message-content"
          ref={contentRef}
          onClick={(e) => {
            const target = e.target as HTMLElement;
            const copyButton = target.closest(
              ".code-copy-btn",
            ) as HTMLButtonElement | null;
            if (copyButton) {
              const wrapper = copyButton.closest(".code-block-wrapper");
              const code = wrapper?.querySelector("pre code");
              const text = code?.textContent ?? "";
              if (text) {
                tauriWriteText(text).catch(() => {
                  // Fallback: standard Web API
                  navigator.clipboard.writeText(text).catch(() => {
                    // Fallback: legacy execCommand
                    const textarea = document.createElement("textarea");
                    textarea.value = text;
                    document.body.appendChild(textarea);
                    textarea.select();
                    document.execCommand("copy");
                    document.body.removeChild(textarea);
                  });
                });
                const originalText = copyButton.textContent;
                copyButton.textContent = t("common.copied");
                window.setTimeout(() => {
                  copyButton.textContent = originalText;
                }, 1200);
              }
              return;
            }
            // A file path the model wrote into the reply: accent like a
            // mention, and the click reveals it in the file manager.
            const pathToken = target.closest(
              ".file-path-token",
            ) as HTMLElement | null;
            if (pathToken?.dataset.path) {
              e.preventDefault();
              openWorkspaceTarget(pathToken.dataset.path, "reveal").catch(
                (error) => {
                  onNotice?.(
                    t("chat.filePathRevealFailed", { error: String(error) }),
                    "warning",
                  );
                },
              );
              return;
            }
            // A picture in the reply: the transcript shows a capped version,
            // the viewer shows the whole one.
            const image = target.closest(
              "img.message-image",
            ) as HTMLImageElement | null;
            if (image) {
              openImagePreview(image);
              return;
            }
            const link = target.closest("a");
            if (link) {
              e.preventDefault();
            }
          }}
          onKeyDown={(e) => {
            // The image rule gives every picture a tab stop, so it has to
            // answer the keyboard the way the mouse already does.
            if (e.key !== "Enter" && e.key !== " ") return;
            const image = (e.target as HTMLElement).closest(
              "img.message-image",
            ) as HTMLImageElement | null;
            if (!image) return;
            e.preventDefault();
            openImagePreview(image);
          }}
        />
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
                // Building the document may re-render diagrams, so it is async.
                void printableMessageHtml(
                  contentRef.current,
                  renderedMainContent,
                )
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
              disabled={!mainContent.trim()}
              title={t("chat.exportTitle")}
            >
              <FontAwesomeIcon icon={faFileArrowDown} />
            </button>
          )}
          {(figures.some((figure) => !figure.pending) ||
            diagrams.some((diagram) => !diagram.pending)) && (
            <button
              type="button"
              className="message-action-btn save-figures"
              onClick={() => {
                const root = contentRef.current;
                // A windowed body may still hold figure slots in blocks that
                // were never scrolled to; hydrating first runs the card
                // pass on them, so every figure of the reply is saved.
                if (!root) return;
                hydrateAllBlocks(root);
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
