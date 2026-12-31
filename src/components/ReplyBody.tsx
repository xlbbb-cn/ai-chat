/**
 * One text body of the transcript, written outside React's reconciler.
 *
 * Lifted out of `ChatMessage.tsx` when an assistant turn became a flow
 * (`utils/turnFlow.ts`): a turn now has one body per stretch of prose between
 * its tool rounds, and every one of them needs the same treatment the single
 * body used to get — markdown rendered per top-level block, figure and diagram
 * cards mounted imperatively, path highlighting, the reply window for long
 * settled bodies, the typewriter reveal and the writing pen for the one body
 * that is still streaming.
 *
 * The container is rendered empty: the markdown subtree is owned imperatively
 * (see `utils/replyBlocks.ts`), so React never touches its children. `scope`
 * names the body in the figure cache (`message id` for a single body,
 * `message id:text-n` for a flow segment) — every body of one message keeps its
 * own card cache and releases it on unmount.
 */
import { memo, useEffect, useLayoutEffect, useMemo, useRef } from "react";
import { splitBubbles } from "../bubbles";
import { openWorkspaceTarget } from "../api";
import { useI18n } from "../i18n";
import { extractFigures, type FigureSpec } from "../utils/figures";
import {
  deferMessageFigureDisposal,
  mountFigures,
  retainMessageFigures,
} from "../utils/figureCard";
import {
  extractDiagrams,
  mountDiagrams,
  type DiagramSpec,
} from "../utils/mermaidDiagrams";
import {
  highlightFileMentions,
  highlightFilePaths,
  highlightPathRefs,
  hydrateLocalImages,
  hideComposerDirectives,
} from "../utils/messageHighlights";
import {
  messageLinkFailedKey,
  messageLinkFrom,
  openMessageLink,
  type MessageLink,
} from "../utils/messageLink";
import {
  renderMarkdownBlocksCachedSafe,
  renderPlainText,
  useKatexReady,
} from "../utils/messageMarkdown";
import {
  createWritingIndicator,
  useStreamedText,
  writingTailHost,
  STREAM_ANIMATED_CHARS,
  STREAM_CHAR_FADE_MS,
  STREAM_CHAR_SPREAD_MS,
  STREAM_CHAR_STAGGER_MS,
  STREAM_CHAR_SPAN_LIMIT,
  WRITING_LOOP_MS,
} from "../utils/messageStream";
import {
  writeReplyBlocks,
  writtenReplyBlocks,
  type MountedBubble,
} from "../utils/replyBlocks";
import {
  releaseReplyWindow,
  writeReplyWindowed,
} from "../utils/replyWindow";
import type { ChatNoticeTone } from "./ChatNotice";
import { writeText as tauriWriteText } from "@tauri-apps/plugin-clipboard-manager";
import "./ChatMessage.css";

export interface ReplyBodyProps {
  /**
   * Unique name of this body in the imperative figure cache: the message id
   * for a single body, `${messageId}:${segmentKey}` for a flow segment.
   */
  scope: string;
  /** Markdown source of this body (already note- and stop-stripped). */
  text: string;
  /** This body is the one still receiving tokens. */
  streaming: boolean;
  /** A user turn: literal text, and its composer directives are hidden. */
  plain?: boolean;
  /** Live composer directives to hide in a plain body. */
  subWorkspace?: string;
  directiveAgents?: string[];
  skills?: string[];
  /** A reply picture was activated: the message opens its viewer. */
  onOpenImage: (img: HTMLImageElement) => void;
  onNotice?: (message: string, tone?: ChatNoticeTone) => void;
  /**
   * Reports whether this body rendered a drawing that can be saved (a figure
   * or a diagram that is no longer pending) — the message's "save figures"
   * action is shown while any of its bodies has one.
   */
  onDrawings?: (scope: string, has: boolean) => void;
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

function ReplyBodyInner({
  scope,
  text,
  streaming,
  plain = false,
  subWorkspace,
  directiveAgents: directiveAgentsProp,
  skills,
  onOpenImage,
  onNotice,
  onDrawings,
}: ReplyBodyProps) {
  const { t } = useI18n();

  /** Open a reply link; a refused destination is reported, never silent. */
  function followLink(link: MessageLink) {
    openMessageLink(link).catch((error) => {
      onNotice?.(
        t(messageLinkFailedKey(link), { error: String(error) }),
        "warning",
      );
    });
  }
  // The composer's directive tokens the plain body hides (see below).
  const directiveAgents = directiveAgentsProp ?? [];

  // The body is throttled while it streams: see `useStreamedText`.
  const streamedText = useStreamedText(text, streaming);
  // Raw HTML stays off, so a figure is cut out of the reply *before* markdown-it
  // runs and leaves a slot token behind (`extractFigures`); `mountFigures`
  // turns each token into a real, sanitised card once the subtree is written.
  // Only a reply draws: what the user typed stays literal, so a pasted `svg`
  // snippet in the composer is still code.
  const katexReady = useKatexReady();
  // Per-block render cache (`renderMarkdownBlocksCachedSafe`): while a reply
  // streams only the last block's source changes between two flushes, so every
  // earlier block is handed back the html it was rendered to last time instead
  // of being highlighted and typeset again. One map per bubble — a bubble is
  // where figure/diagram slot indices are numbered, and the bubbles of a reply
  // are rendered one after the other — and dropped when the streaming flag or
  // KaTeX's readiness flips, because either changes what every block renders
  // to. See the `rendered` memo below.
  const blockHtmlCacheRef = useRef<{
    flags: string;
    bubbles: Map<string, string>[];
  }>({ flags: "", bubbles: [] });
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
    if (plain) {
      return {
        blocks: null,
        html: renderPlainText(streamedText),
        figures: [],
        diagrams: [],
      };
    }
    // See `blockHtmlCacheRef`: a global input change empties the cache.
    const cacheFlags = `${streaming ? "stream" : "settled"}|${katexReady ? "katex" : "raw"}`;
    const blockCache = blockHtmlCacheRef.current;
    if (blockCache.flags !== cacheFlags) {
      blockCache.flags = cacheFlags;
      blockCache.bubbles.length = 0;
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
    const blocks = splitBubbles(streamedText).map((block, index) => {
      const extracted = extractFigures(block, { streaming: streaming });
      // Mermaid runs second: an ordinary fence survives `extractFigures`
      // verbatim, so both kinds of drawing can share one reply.
      const drawn = extractDiagrams(extracted.markdown, {
        streaming: streaming,
      });
      figures.push(...extracted.figures);
      diagrams.push(...drawn.diagrams);
      let bubbleCache = blockCache.bubbles[index];
      if (!bubbleCache) {
        bubbleCache = new Map<string, string>();
        blockCache.bubbles[index] = bubbleCache;
      }
      return renderMarkdownBlocksCachedSafe(drawn.markdown, bubbleCache);
    });
    // A marker that split the reply differently left trailing bubble caches
    // behind that the next pass would not reach.
    blockCache.bubbles.length = blocks.length;
    const html = blocks
      .map((bubble) => `<div class="reply-bubble">${bubble.join("")}</div>`)
      .join("");
    return { blocks, html, figures, diagrams };
    // `katexReady` re-renders math that fell back to raw text while the module
    // was still loading.
  }, [streamedText, streaming, plain, katexReady]);
  const renderedBlocks = rendered.blocks;
  const renderedMainContent = rendered.html;
  const figures = rendered.figures;
  const diagrams = rendered.diagrams;

  const contentRef = useRef<HTMLDivElement>(null);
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
    const messageId = scope;
    retainMessageFigures(messageId);
    return () => deferMessageFigureDisposal(messageId);
  }, [scope]);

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
    const streamingChanged = mountedStreamingRef.current !== streaming;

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
          messageId: scope,
          streaming: streaming,
        });
      } catch (error) {
        console.error("Figure card failed to mount", error);
      }
      // Mermaid renders asynchronously, so the card is placed here and paints
      // itself when its chunk has loaded and the SVG is ready.
      try {
        mountDiagrams(el, diagrams, { messageId: scope });
      } catch (error) {
        console.error("Diagram card failed to mount", error);
      }
      if (plain) return;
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
      mountedStreamingRef.current = streaming;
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
      if (plain) {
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
    // bubble hides `#folder`, `+token` and `/name` (the composer's status bar
    // states the choices). The key guards the walk so it runs once per
    // directive set — a restored history paints its bubbles before the
    // session's folder and roles have been fetched.
    if (plain) {
      const key = [
        subWorkspace ?? "",
        ...directiveAgents,
        ...(skills ?? []),
      ].join("\n");
      if (key !== appliedDirectivesRef.current) {
        hideComposerDirectives(el, {
          subWorkspace,
          agentTokens: directiveAgents,
          skills: skills,
        });
        appliedDirectivesRef.current = key;
      }
    }

    // Pen: visible for the whole live turn, pinned to the typewriter's tail.
    if (plain || !streaming) {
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

    if (!streaming) {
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

  // The message's "save figures" action reads this: a settled drawing is what
  // the button saves, and a body reports the moment its pipeline produced one.
  const savable =
    figures.some((figure) => !figure.pending) ||
    diagrams.some((diagram) => !diagram.pending);
  useEffect(() => {
    onDrawings?.(scope, savable);
  }, [onDrawings, scope, savable]);
  useEffect(() => () => onDrawings?.(scope, false), [onDrawings, scope]);

  return (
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
              onOpenImage(image);
              return;
            }
            // A link in the reply: http(s) opens the browser, `file:` opens
            // the file (or reveals it when its type is not displayable).
            const link = messageLinkFrom(target);
            if (link) {
              e.preventDefault();
              followLink(link);
              return;
            }
          }}
          onKeyDown={(e) => {
            // The image rule gives every picture a tab stop, so it has to
            // answer the keyboard the way the mouse already does.
            if (e.key !== "Enter" && e.key !== " ") return;
            const target = e.target as HTMLElement;
            const image = target.closest(
              "img.message-image",
            ) as HTMLImageElement | null;
            if (image) {
              e.preventDefault();
              onOpenImage(image);
              return;
            }
            // A link anchor carries `role="link"` and a tab stop but no
            // `href`, so Enter/Space are ours to answer too.
            const link = messageLinkFrom(target);
            if (link) {
              e.preventDefault();
              followLink(link);
            }
          }}
        />
  );
}

/**
 * Memoised on purpose: an assistant turn re-renders on every streamed token,
 * while only the one body that is still streaming changed — a settled body's
 * text is the same string, so its markdown, its DOM and its cards are left
 * exactly as they are.
 */
export const ReplyBody = memo(ReplyBodyInner);
