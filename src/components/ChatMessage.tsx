import type {
  BackgroundTaskState,
  ChatInjection,
  Message,
  MessageContent,
  TurnUsageMeta,
} from "../types";
import {
  memo,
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
import MarkdownIt from "markdown-it";
import "highlight.js/styles/github.css";
import "katex/dist/katex.min.css";
import {
  katexMathPlugin,
  isKatexReady,
  onKatexReady,
} from "../utils/markdownMath";
import hljs from "../utils/highlight";
import { escapeHtml } from "../utils/format";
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
import { renderMarkdownBlocks } from "../utils/markdownBlocks";
import {
  writeReplyBlocks,
  writeReplyBulk,
  type MountedBubble,
} from "../utils/replyBlocks";
import {
  openWorkspaceTarget,
  readWorkspaceImage,
  statWorkspacePaths,
} from "../api";
// `t` (module-level) is used by the markdown-it renderer rules, which run
// outside the React tree; the hook keeps the component re-rendering on change.
import { takeGenerationStopped, t as text, useI18n } from "../i18n";
import type { Locale, MessageKey, TranslateVars } from "../i18n";
import type { ChatNoticeTone } from "./ChatNotice";
import {
  FontAwesomeIcon,
  faCircleInfo,
  faCodeBranch,
  faFileArrowDown,
  faChevronDown,
  faImages,
  faPen,
  faPenToSquare,
  faRotateRight,
  faTrash,
} from "../icons";
import "./ChatMessage.css";

import { writeText as tauriWriteText } from "@tauri-apps/plugin-clipboard-manager";

/**
 * Image sources a reply may embed.
 *
 * A markdown image is the one construct that turns text into a live element
 * that fetches something, so it is limited to what cannot reach a local file:
 * http(s) and an inline raster. Anything else is shown as its alt text.
 */
const SAFE_IMAGE_SRC =
  /^(?:https?:\/\/|data:image\/(?:png|jpe?g|gif|webp|bmp);base64,)/i;

/**
 * Sources a reply may embed that live inside the workspace.
 *
 * A markdown image source is by definition meant as a picture, so the only
 * question is where it lives: a remote URL or an inline raster renders as it
 * stands (`SAFE_IMAGE_SRC`), anything else is attempted as a workspace path —
 * and only when it names an image file. The Rust sandbox decides whether the
 * path really resolves; a refusal falls back to the alt text.
 */
const LOCAL_IMAGE_EXT = /\.(png|jpe?g|gif|webp|bmp|svg|ico|avif)$/i;

/** `src` as a workspace path, or `null` when it is not one. */
function localImageSrc(src: string): string | null {
  let trimmed = src.trim();
  if (!trimmed || trimmed.includes("://")) return null;
  // markdown-it percent-encodes a link destination (`E:\ws\pic.png` arrives
  // as `E:%5Cws%5Cpic.png`), so decode before the extension test and before
  // the sandbox sees the path. A `%` that is not an encoding is refused.
  try {
    trimmed = decodeURIComponent(trimmed);
  } catch {
    return null;
  }
  // markdown-it's typographer turns a leading `..` into the ellipsis glyph
  // (`..\pic.png` arrives as `…\pic.png`); restore it like `filePathToken`.
  const unellipsed = trimmed.startsWith("…")
    ? ".." + trimmed.slice(1)
    : trimmed;
  return LOCAL_IMAGE_EXT.test(unellipsed) ? unellipsed : null;
}

/** A 1×1 transparent GIF: the placeholder src until the sandbox answers. */
const TRANSPARENT_PIXEL =
  "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7";

/**
 * Build the reply renderer.
 *
 * Only a reply is markdown: it may draw (fenced code, KaTeX, a remote image
 * inside the safe source list). What the user typed is not markdown at all —
 * see `renderPlainText` — so `**bold**`, `# heading` or `![a](b)` stay exactly
 * those characters in the user's own bubble. Raw HTML is off in both cases.
 */
function createMarkdown(): MarkdownIt {
  const instance = new MarkdownIt({
    // Disable raw HTML and auto-linking to prevent navigation vectors.
    html: false,
    linkify: false,
    typographer: true,
    breaks: true,
  });

  instance.renderer.rules.fence = (tokens, idx) => {
    const token = tokens[idx];
    const info = token.info ? token.info.trim().split(/\s+/g)[0] : "";
    const language = info && hljs.getLanguage(info) ? info : "";
    const code = escapeHtml(token.content);
    const highlighted = language
      ? hljs.highlight(token.content, { language }).value
      : code;
    const className = language
      ? `language-${instance.utils.escapeHtml(language)}`
      : "";

    return `
      <div class="code-block-wrapper">
        <div class="code-block-toolbar">
          <button type="button" class="code-copy-btn">${escapeHtml(text("common.copy"))}</button>
        </div>
        <pre class="hljs"><code class="${className}">${highlighted}</code></pre>
      </div>
    `;
  };

  // Remove markdown link parsing entirely ([text](url), autolink) and strip any
  // fallback anchor tokens.
  instance.disable(["link", "autolink"]);
  instance.renderer.rules.link_open = () => "<span>";
  instance.renderer.rules.link_close = () => "</span>";

  // `image` is the one markdown rule that emits a live element from text, so
  // its source is vetted here instead of relying on link validation. A source
  // that is neither a remote URL nor an inline raster may still be a workspace
  // path: it renders as a placeholder the layout effect fills from the Rust
  // sandbox (`hydrateLocalImages`), and falls back to its alt text when the
  // sandbox refuses it.
  instance.renderer.rules.image = (tokens, idx, options, _env, self) => {
    const token = tokens[idx];
    const src = token.attrGet("src") ?? "";
    const alt = token.content ?? "";
    if (SAFE_IMAGE_SRC.test(src)) {
      token.attrSet("alt", alt);
      token.attrSet("loading", "lazy");
      token.attrSet("referrerpolicy", "no-referrer");
      token.attrJoin("class", "message-image");
      return self.renderToken(tokens, idx, options);
    }
    const local = localImageSrc(src);
    if (local) {
      return `<img class="message-image message-image-local" alt="${escapeHtml(
        alt || local,
      )}" loading="lazy" data-local-src="${escapeHtml(local)}" src="${TRANSPARENT_PIXEL}">`;
    }
    return escapeHtml(alt || src);
  };

  // Render `$...$` / `$$...$$` formulas with KaTeX.
  instance.use(katexMathPlugin);
  return instance;
}

/** Reply body: only markdown-rendered text in the transcript. */
const md = createMarkdown();

/**
 * Flips once when the lazily loaded KaTeX module arrives (see
 * `utils/markdownMath.ts`). Math rendered before that shows the escaped
 * source; this state bumps the render memo so every message re-renders its
 * formulas as real markup the moment the module is in.
 */
function useKatexReady(): boolean {
  const [ready, setReady] = useState(isKatexReady);
  useEffect(() => onKatexReady(() => setReady(true)), []);
  return ready;
}

/**
 * Render markdown without letting a renderer failure escape.
 *
 * markdown-it, highlight.js and KaTeX are all driven by the message text, and a
 * throw here would blank the whole transcript (React unmounts the tree on an
 * uncaught render error). A failure therefore degrades to the escaped literal
 * text: the message stays readable and nothing it contains becomes markup.
 */
function renderMarkdown(instance: MarkdownIt, source: string): string {
  try {
    return instance.render(source);
  } catch (error) {
    console.error("Markdown rendering failed", error);
    return `<pre class="markdown-fallback">${escapeHtml(source)}</pre>`;
  }
}

/**
 * Render the user's own text exactly as typed.
 *
 * A user turn is not markdown: `# heading`, `**bold**`, `[a](b)` and a pasted
 * `svg` snippet are all just characters the user wrote, so none of them may
 * become structure or an element. The text is HTML-escaped and laid out by
 * CSS (`white-space: pre-wrap`), which keeps line breaks and runs of spaces
 * without a markdown parser in the middle.
 */
function renderPlainText(source: string): string {
  return `<div class="message-plain-text">${escapeHtml(source)}</div>`;
}

/**
 * Render one bubble as the list of top-level blocks it is made of.
 *
 * Same contract as `renderMarkdown`: markdown-it, highlight.js and KaTeX are all
 * driven by the message text, and a throw here must not blank the transcript, so
 * a failure degrades to the escaped literal text as a single block.
 */
function renderMarkdownBlocksSafe(source: string): string[] {
  try {
    return renderMarkdownBlocks(md, source);
  } catch (error) {
    console.error("Markdown rendering failed", error);
    return [`<pre class="markdown-fallback">${escapeHtml(source)}</pre>`];
  }
}

/**
 * Rules only a reply's own markup needs.
 *
 * The shared shell — light palette, prose rules, page box — lives in
 * `utils/printDocument`; what stays here is what a chat message adds: figure
 * cards, plus the canvas and frame substitutions a clone cannot carry.
 */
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
   * Live background work for this turn. Only the newest assistant message gets
   * it, so the group is drawn once — between the todo list and the body.
   */
  backgroundTasks?: BackgroundTaskState[];
  backgroundWaiting?: number;
  /**
   * Skill names in the workspace. A `/name` token in a user message is only
   * highlighted when it names one of these, so a path such as `/usr/bin` or a
   * `1/2` fraction stays plain text.
   */
  skillNames?: string[];
  /**
   * Agent tokens (`+agent`, without the `+`) known in the roster. A `+token`
   * in a user message is highlighted only when it names one of them, so
   * arithmetic such as `2 + 2` and `C++` stays plain text.
   */
  agentTokens?: string[];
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

/**
 * Strip the inline "Attached File" blocks from a user message body.
 *
 * `partsForContent` inlines a text attachment as
 * `<details><summary>Attached File: NAME — already provided below</summary>`
 * followed by a fenced code region and `</details>`. The file's bytes are
 * already named by the accent `@mention` token, so the transcript hides the
 * whole block instead of repeating it as escaped source text.
 *
 * The end must not be found by lazily searching for the first `</details>`:
 * the inlined content is arbitrary file text, and a source file that itself
 * contains `</details>` (this component does) would cut the match short and
 * leak the rest of the file into the bubble as literal text. The generated
 * block always closes with its fenced region, so the match is anchored to
 * that structure: the summary line, an opening fence, the content, and the
 * closing fence directly before `</details>`. The one remaining ambiguity —
 * file text that itself holds a ` ``` ` line immediately followed by
 * `</details>` — is the same point where the markdown fence itself would
 * break, so it is accepted here.
 */
const ATTACHED_FILE_BLOCK_RE =
  /<details><summary>Attached File:[^<]*<\/summary>\n\n```[^\n]*\n[\s\S]*?\n```\n<\/details>/g;

function stripAttachedFileBlocks(text: string): string {
  return text.replace(ATTACHED_FILE_BLOCK_RE, "").trim();
}

/** Extract the textual portion of a multimodal `MessageContent`. */
function contentToText(content: MessageContent): string {
  if (typeof content === "string") return content;
  const parts: string[] = [];
  for (const part of content) {
    if (part.type === "text") {
      parts.push(part.text);
    }
  }
  return parts.join("");
}

/**
 * Wrap `@file#lines` mentions in the body with an accent span.
 *
 * A mention is how the user references an attached file, so it reads as a
 * reference rather than as prose — the accent is the same colour a link
 * already wears. Code, formulas and links are skipped: there an `@` is
 * literal text that must not be recoloured.
 */
function highlightFileMentions(root: HTMLElement) {
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const nodes: Text[] = [];
  while (walker.nextNode()) nodes.push(walker.currentNode as Text);

  // Mirrors `parseFileMentions` in `fileMention.ts`: `@path` (or `@@name` for a
  // file in the workspace tmp folder), then an optional `#12` / `#12-24` /
  // `#12-` range.
  const token = /@@?[^\s@#<>]+(?:#\d+(?:-\d*)?)?/g;

  for (const node of nodes) {
    const text = node.data;
    if (!text.includes("@")) continue;
    if (node.parentElement?.closest("pre, code, a, .katex, button")) continue;

    const fragment = document.createDocumentFragment();
    let cursor = 0;
    let found = false;
    token.lastIndex = 0;
    let match: RegExpExecArray | null;
    while ((match = token.exec(text)) !== null) {
      // Only a token that opens the line or follows whitespace is a mention.
      if (match.index > 0 && !/\s/.test(text[match.index - 1])) continue;
      found = true;
      if (match.index > cursor) {
        fragment.appendChild(
          document.createTextNode(text.slice(cursor, match.index)),
        );
      }
      const span = document.createElement("span");
      span.className = "file-mention-token";
      span.textContent = match[0];
      fragment.appendChild(span);
      cursor = match.index + match[0].length;
    }
    if (!found) continue;
    if (cursor < text.length) {
      fragment.appendChild(document.createTextNode(text.slice(cursor)));
    }
    node.replaceWith(fragment);
  }
}

/**
 * Wrap *legacy* `&path` references in the body with the same accent span
 * `@file` mentions wear.
 *
 * The `&` token was merged into `@` — a file the model cannot read now travels
 * as a path under the same token — so the composer no longer produces one.
 * Messages written before the merge still carry them, and this keeps those
 * readable instead of rewriting history. The rule stays narrow: the `&` must
 * open the line or follow whitespace, and the token ends at a stop character,
 * so `R&D`, `A & B` and a shell's `&&` stay prose. Trailing punctuation belongs
 * to the sentence, not to the path.
 */
function highlightPathRefs(root: HTMLElement) {
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const nodes: Text[] = [];
  while (walker.nextNode()) nodes.push(walker.currentNode as Text);

  const token = /&[^\s&@#<>]+/g;

  for (const node of nodes) {
    const text = node.data;
    if (!text.includes("&")) continue;
    // Already wrapped tokens are skipped, which keeps a re-run idempotent.
    if (
      node.parentElement?.closest(
        "pre, code, a, .katex, button, .file-mention-token",
      )
    )
      continue;

    const fragment = document.createDocumentFragment();
    let cursor = 0;
    let found = false;
    token.lastIndex = 0;
    let match: RegExpExecArray | null;
    while ((match = token.exec(text)) !== null) {
      // Only a token that opens the line or follows whitespace is a reference.
      if (match.index > 0 && !/\s/.test(text[match.index - 1])) continue;
      const raw = match[0].replace(/[.,;:!?，。；：！？)\]}"']+$/, "");
      if (raw.length < 2) continue;
      found = true;
      if (match.index > cursor) {
        fragment.appendChild(
          document.createTextNode(text.slice(cursor, match.index)),
        );
      }
      const span = document.createElement("span");
      span.className = "file-mention-token";
      span.textContent = raw;
      fragment.appendChild(span);
      cursor = match.index + raw.length;
    }
    if (!found) continue;
    if (cursor < text.length) {
      fragment.appendChild(document.createTextNode(text.slice(cursor)));
    }
    node.replaceWith(fragment);
  }
}
/**
 * Wrap file paths written into a reply body with an accent span that opens
 * the file manager at that file on click.
 *
 * A reply cites workspace files all day (`open src/App.tsx`), and until now
 * that citation was prose the reader had to copy out by hand. The accent a
 * `@mention` wears marks it as a reference, and the click is the gesture a
 * path already has in the tool-call rows — reveal, never an open, so a
 * citation cannot launch anything.
 *
 * The rule stays narrow so prose keeps its shape: the token needs a folder
 * separator and a file extension (`and/or`, `TCP/IP`, `3/4` and `chapter 4.2`
 * all stay text), a URL is refused (`https://…` is a link, not a path), and
 * trailing punctuation is left to the sentence. Inline code renders — that is
 * how a plan writes a path — while fenced blocks stay literal.
 *
 * Narrow as the rule is, a token is not yet a promise: `3.10/3.11` is a
 * version list, a stale citation outlives its file, and a path outside the
 * workspace resolves nowhere. So every candidate batch-checks against the
 * sandbox (`statWorkspacePaths`, cached per session) and only a file that is
 * actually there wears the accent; the rest stays prose.
 */

/**
 * Which paths the sandbox can locate, cached for the session: a streamed
 * rebuild re-runs this pass on every token, and a citation answered once
 * must never be asked about again.
 */
const pathExistsCache = new Map<string, boolean>();

/** Paths with a batch check in flight — a rebuild mid-flight re-uses them. */
const inFlightPaths = new Set<string>();

function highlightFilePaths(root: HTMLElement) {
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const nodes: Text[] = [];
  while (walker.nextNode()) nodes.push(walker.currentNode as Text);

  // A candidate is a run of non-space characters; `filePathToken` decides
  // whether it reads as a path.
  const candidate = /[^\s`"'<>|]+/g;
  // Paths this pass meets for the first time: one batch invoke covers them
  // all, answered by the demotion below.
  const unknownPaths = new Set<string>();

  for (const node of nodes) {
    const nodeText = node.data;
    if (!nodeText.includes("/") && !nodeText.includes("\\")) continue;
    // Already wrapped tokens are skipped, which keeps a re-run idempotent.
    // Inline `code` is deliberately absent: that is how a plan writes a path.
    if (
      node.parentElement?.closest(
        "pre, a, .katex, button, .file-mention-token, .file-path-token",
      )
    )
      continue;

    const fragment = document.createDocumentFragment();
    let cursor = 0;
    let found = false;
    candidate.lastIndex = 0;
    let match: RegExpExecArray | null;
    while ((match = candidate.exec(nodeText)) !== null) {
      // Only a token that opens the line or follows whitespace is a path.
      if (match.index > 0 && !/\s/.test(nodeText[match.index - 1])) continue;
      const path = filePathToken(match[0]);
      if (!path) continue;
      found = true;
      if (match.index > cursor) {
        fragment.appendChild(
          document.createTextNode(nodeText.slice(cursor, match.index)),
        );
      }
      // A chip promises "reveal on click", so it only forms when the
      // sandbox can locate the file: the batch check below answers every
      // path met for the first time, and a citation that fails renders as
      // plain prose instead of a dead link.
      const answered = pathExistsCache.get(path);
      const unknown = answered === undefined;
      if (unknown && !inFlightPaths.has(path)) {
        unknownPaths.add(path);
        inFlightPaths.add(path);
      }
      if (unknown || answered === true) {
        const span = document.createElement("span");
        span.className = "file-path-token";
        span.dataset.path = path;
        if (unknown) span.dataset.pending = "1";
        span.textContent = path;
        span.title = text("chat.filePathRevealTitle");
        fragment.appendChild(span);
      } else {
        fragment.appendChild(document.createTextNode(path));
      }
      cursor = match.index + path.length;
    }
    if (!found) continue;
    if (cursor < nodeText.length) {
      fragment.appendChild(document.createTextNode(nodeText.slice(cursor)));
    }
    node.replaceWith(fragment);
  }

  // One invoke per rebuild for the paths this pass met for the first time;
  // the cache keeps a streamed rebuild from re-asking about the same file.
  if (unknownPaths.size > 0) {
    const paths = Array.from(unknownPaths);
    statWorkspacePaths(paths)
      .then((exists) => {
        const missing = new Set<string>();
        paths.forEach((path, index) => {
          pathExistsCache.set(path, exists[index] === true);
          if (exists[index] !== true) missing.add(path);
          inFlightPaths.delete(path);
        });
        // Spans painted before the answer arrived are demoted in place; a
        // rebuild that already knows renders plain text from the start.
        root
          .querySelectorAll<HTMLElement>(".file-path-token[data-pending]")
          .forEach((span) => {
            if (missing.has(span.dataset.path ?? "")) {
              span.replaceWith(
                document.createTextNode(span.textContent ?? ""),
              );
            }
          });
      })
      .catch(() => {
        // The sandbox is unreachable: leave the chips optimistically
        // clickable rather than stripping the feature over a transport error.
        paths.forEach((path) => inFlightPaths.delete(path));
      });
  }
}

/** Trailing punctuation belongs to the sentence, not to the file. */
const FILE_PATH_TRAILING = /[.,;:!?)，。；：！？…）】》」』"']+$/;

/**
 * Whether a candidate run of characters reads as a file path — and the path
 * itself once the wrapping characters and trailing punctuation are off it.
 *
 * `..` climbing is not refused here: whether a path really stays inside the
 * workspace is decided by the Rust sandbox, which canonicalises it. A token
 * that fails there surfaces as a notice on click instead of being guessed at
 * in the webview.
 */
function filePathToken(raw: string): string | null {
  const cleaned = raw
    .replace(FILE_PATH_TRAILING, "")
    .replace(/^[`"'<(（【]+/, "");
  // markdown-it's typographer turns a leading `..` into the ellipsis glyph,
  // which would fail the head test below — a parent-relative path
  // (`..\data\tmp\notes.txt`) arrives as `…\data\tmp\notes.txt`. Restore it so
  // the click target is the real path, not the glyph.
  const unellipsed = cleaned.startsWith("…")
    ? ".." + cleaned.slice(1)
    : cleaned;
  if (unellipsed.length < 3) return null;
  if (unellipsed.includes("://")) return null;
  const separator = unellipsed.search(/[\\/]/);
  if (separator < 0) return null;
  const head = unellipsed.slice(0, separator);
  // A drive letter (`E:\…`), a relative head (`./src`, `../src`) or a plain
  // name; anything else (`see:src/…`) reads as prose.
  if (head.length > 0 && !/^(?:[A-Za-z]:|[\w.@+-]+)$/.test(head)) return null;
  if (!/\.[A-Za-z0-9][A-Za-z0-9+.-]*$/.test(unellipsed)) return null;
  return unellipsed;
  return cleaned;
}

/**
 * Fill the placeholder `<img>`s a local `![](path)` rendered with data URLs
 * from the Rust sandbox.
 *
 * The webview cannot read a file on its own, so every local image costs one
 * `read_workspace_image` invoke; the cache keeps a streamed rebuild from
 * re-reading the same file, and a refused path stays refused. A refusal is
 * silent — the alt text the markdown carried is better than a broken glyph,
 * and a streaming reply must not interrupt itself to report a missing file.
 */
/** Cap on cached data URLs: a reply references a handful of images, and each
 *  entry can hold ~10 MB of base64, so the cache is bounded FIFO — eviction
 *  only ever costs one re-invoke, never a wrong picture. */
const LOCAL_IMAGE_CACHE_MAX = 32;

const localImageDataUrls = new Map<string, string | null>();

function cacheLocalImage(src: string, dataUrl: string | null) {
  if (localImageDataUrls.size >= LOCAL_IMAGE_CACHE_MAX) {
    const oldest = localImageDataUrls.keys().next().value;
    if (oldest !== undefined) localImageDataUrls.delete(oldest);
  }
  localImageDataUrls.set(src, dataUrl);
}

function hydrateLocalImages(root: HTMLElement) {
  root
    .querySelectorAll<HTMLImageElement>(
      "img.message-image-local[data-local-src]",
    )
    .forEach((img) => {
      const src = img.dataset.localSrc ?? "";
      if (!src) return;
      const cached = localImageDataUrls.get(src);
      if (cached === undefined) {
        // Reserve the slot so a rebuild mid-flight never re-reads the file.
        cacheLocalImage(src, null);
        readWorkspaceImage(src)
          .then((dataUrl) => {
            cacheLocalImage(src, dataUrl);
            if (img.isConnected && img.dataset.localSrc === src) {
              img.src = dataUrl;
            }
          })
          .catch(() => {
            cacheLocalImage(src, null);
            if (!img.isConnected || img.dataset.localSrc !== src) return;
            img.replaceWith(document.createTextNode(img.alt || src));
          });
        return;
      }
      if (cached) {
        img.src = cached;
      } else {
        img.replaceWith(document.createTextNode(img.alt || src));
      }
    });
}

/**
 * Wrap `/skill-name` mentions in the body with the same accent span `@file`
 * mentions wear — a slash token is a reference to a workspace skill, not prose.
 *
 * Mirrors `activeSlashQuery` in `slashMention.ts`: the `/` must open the line or
 * follow whitespace. A token only counts when it names a known skill (see
 * `skillNames`), so paths (`/usr/bin`) and fractions stay untouched, and
 * trailing punctuation is left outside the token.
 */
function highlightSkillMentions(root: HTMLElement, known: Set<string>) {
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const nodes: Text[] = [];
  while (walker.nextNode()) nodes.push(walker.currentNode as Text);

  const token = /\/([^\s/@#<>]+)/g;

  for (const node of nodes) {
    const text = node.data;
    if (!text.includes("/")) continue;
    // Already wrapped tokens are skipped, which keeps a re-run idempotent.
    if (
      node.parentElement?.closest(
        "pre, code, a, .katex, button, .file-mention-token",
      )
    )
      continue;

    const fragment = document.createDocumentFragment();
    let cursor = 0;
    let found = false;
    token.lastIndex = 0;
    let match: RegExpExecArray | null;
    while ((match = token.exec(text)) !== null) {
      if (match.index > 0 && !/\s/.test(text[match.index - 1])) continue;
      // Punctuation belongs to the sentence, not to the skill name.
      const raw = match[0].replace(/[.,;:!?)\]}"']+$/, "");
      if (!known.has(raw.slice(1))) continue;
      found = true;
      if (match.index > cursor) {
        fragment.appendChild(
          document.createTextNode(text.slice(cursor, match.index)),
        );
      }
      const span = document.createElement("span");
      span.className = "file-mention-token";
      span.textContent = raw;
      fragment.appendChild(span);
      cursor = match.index + raw.length;
    }
    if (!found) continue;
    if (cursor < text.length) {
      fragment.appendChild(document.createTextNode(text.slice(cursor)));
    }
    node.replaceWith(fragment);
  }
}

/**
 * Wrap `+agent` mentions in the body with the same accent span `@file` and
 * `/skill` mentions wear. Only a token naming a known agent is highlighted:
 * `+` is an ordinary character in arithmetic (`2 + 2`) and in `C++`, so an
 * unknown token must stay exactly as typed.
 */
function highlightAgentMentions(root: HTMLElement, known: Set<string>) {
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const nodes: Text[] = [];
  while (walker.nextNode()) nodes.push(walker.currentNode as Text);

  const token = /\+([^\s+@/<>#]+)/g;

  for (const node of nodes) {
    const text = node.data;
    if (!text.includes("+")) continue;
    // Already wrapped tokens are skipped, which keeps a re-run idempotent.
    if (
      node.parentElement?.closest(
        "pre, code, a, .katex, button, .file-mention-token",
      )
    )
      continue;

    const fragment = document.createDocumentFragment();
    let cursor = 0;
    let found = false;
    token.lastIndex = 0;
    let match: RegExpExecArray | null;
    while ((match = token.exec(text)) !== null) {
      // Only a token that opens the line or follows whitespace is a mention.
      if (match.index > 0 && !/\s/.test(text[match.index - 1])) continue;
      // Punctuation belongs to the sentence, not to the agent token.
      const raw = match[0].replace(/[.,;:!?，。；：！？)\]}"']+$/, "");
      const name = raw.slice(1);
      if (!known.has(name)) continue;
      found = true;
      if (match.index > cursor) {
        fragment.appendChild(
          document.createTextNode(text.slice(cursor, match.index)),
        );
      }
      const span = document.createElement("span");
      span.className = "file-mention-token";
      span.textContent = raw;
      fragment.appendChild(span);
      cursor = match.index + raw.length;
    }
    if (!found) continue;
    if (cursor < text.length) {
      fragment.appendChild(document.createTextNode(text.slice(cursor)));
    }
    node.replaceWith(fragment);
  }
}

/**
 * Lift the backend's `[System] …` notices out of a reply body.
 *
 * Compression, output-token continuation and todo suspension are notes *about*
 * the turn, not model output, so they must not break up the prose. The
 * backend writes each one as `\n\n{notice}\n\n` (`llm_complete/engine.rs`); that
 * paragraph shape is the wire format parsed here, which also catches a notice
 * that landed inside a code fence because a `length` cut left it open.
 *
 * Only the leading separator is consumed, so two adjacent notices still match
 * one another and the seam keeps exactly one blank line. Notices are single
 * lines (`[^\n]*`); the outer blank lines are trimmed afterwards.
 */
function splitSystemNotes(text: string): { body: string; notes: string[] } {
  if (!text.includes("[System]")) return { body: text, notes: [] };
  const notes: string[] = [];
  const body = text
    .replace(/\r\n?/g, "\n")
    .replace(
      /(?:^|\n{2,})\[System\][ \t]*([^\n]*)(?=\n{2,}|$)/g,
      (_match, note: string) => {
        const value = note.trim();
        if (value) notes.push(value);
        return "";
      },
    )
    .replace(/^\n+/, "")
    .replace(/\n+$/, "");
  return { body, notes };
}

function extractEmbeddedThoughtProcess(content: string): {
  reasoningContent: string;
  mainContent: string;
} {
  const detailsPrefix = "<details><summary>Thought Process</summary>";
  const detailsSuffix = "</details>";

  const trimmed = content.trimStart();
  if (!trimmed.startsWith(detailsPrefix)) {
    return { reasoningContent: "", mainContent: content };
  }

  const endIdx = trimmed.indexOf(detailsSuffix);
  if (endIdx < 0) {
    return { reasoningContent: "", mainContent: content };
  }

  const reasoningContent = trimmed.slice(detailsPrefix.length, endIdx).trim();
  const mainContent = trimmed.slice(endIdx + detailsSuffix.length).trimStart();

  return { reasoningContent, mainContent };
}

/** Clock label for a mid-turn injection ("14:03"), local time. */
function formatInjectionTime(createdAtMs: number): string {
  if (!createdAtMs) return "";
  return new Date(createdAtMs).toLocaleTimeString(undefined, {
    hour: "2-digit",
    minute: "2-digit",
  });
}

/**
 * One turn's cost as the muted footer next to a finished reply's action
 * buttons: duration, total tokens, and — only when the provider reported
 * prompt caching — the turn's cache hit. A turn without usage feedback never
 * reaches this function (`usage_meta` is simply absent), so a missing figure
 * is never rendered as a zero.
 */
function formatTurnMeta(
  meta: TurnUsageMeta,
  t: (key: MessageKey, vars?: TranslateVars) => string,
  locale: Locale,
): string {
  // Below a minute the tenth of a second is still meaningful (most turns sit
  // there); past it, whole seconds keep the line short and stable.
  const duration =
    meta.duration_ms < 59_950
      ? t("chat.turnDurationSeconds", {
          seconds: (Math.max(0, meta.duration_ms) / 1000).toFixed(1),
        })
      : (() => {
          const totalSeconds = Math.round(meta.duration_ms / 1000);
          return t("chat.turnDurationMinutes", {
            minutes: Math.floor(totalSeconds / 60),
            seconds: totalSeconds % 60,
          });
        })();
  const tokens = t("chat.turnTokens", {
    count: Math.round(meta.total_tokens).toLocaleString(locale),
  });
  if (meta.hit_ratio === undefined) {
    return t("chat.turnMeta", { duration, tokens });
  }
  return t("chat.turnMetaWithCache", {
    duration,
    tokens,
    percent: Math.round(meta.hit_ratio * 100),
  });
}

/**
 * One mid-turn injection as it reads in the transcript.
 *
 * A note longer than three lines folds: a pasted paragraph otherwise pushes the
 * reply it belongs to out of view, and one turn is meant to stay scannable.
 * Whether the text really overflows is *measured* after paint rather than
 * counted from `\n` — a single long line wraps past three rows while a two-line
 * note never reaches the limit — so a note that fits gets no dead "show more"
 * action.
 */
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

/**
 * Upper bound on the text the streaming typewriter animates per commit. A
 * mid-stream markdown rewrite (an opening `**` turning into real bold) changes
 * a whole paragraph; without the cap that paragraph would re-fade at once.
 */
const STREAM_ANIMATED_CHARS = 400;

/**
 * How often the streamed markdown is parsed and committed. Unlike the old
 * typewriter this is not tied to the fade length: each character carries its
 * own start time on a timeline that survives the next `innerHTML` rebuild, so
 * a commit only decides how often new text is picked up.
 */
const STREAM_FLUSH_MS = 110;

/** Fade length per character. Mirrors `--t-dur-stream` in App.css. */
const STREAM_CHAR_FADE_MS = 200;

/**
 * Longest spread between the first and last character of one commit. Kept
 * below `STREAM_FLUSH_MS` so the next commit always starts after every
 * character of this one has started — reading order never inverts.
 */
const STREAM_CHAR_SPREAD_MS = 90;

/** Per-character delay cap; larger commits compress to stay inside the spread. */
const STREAM_CHAR_STAGGER_MS = 14;

/**
 * Upper bound on the spans built per commit. A burst that delivers a whole
 * paragraph shares one span between adjacent characters instead of creating
 * hundreds of animated elements.
 */
const STREAM_CHAR_SPAN_LIMIT = 120;

/**
 * Throttle a streaming reply to one markdown commit per `STREAM_FLUSH_MS`.
 * State is updated from an interval that always reads the latest prop, so the
 * timer never restarts as tokens arrive. When the turn ends the full text is
 * returned immediately instead of waiting for the next tick.
 */
function useStreamedText(text: string, streaming: boolean): string {
  const [shown, setShown] = useState(text);
  const latest = useRef(text);
  latest.current = text;

  useEffect(() => {
    if (!streaming) {
      setShown(latest.current);
      return;
    }
    const timer = window.setInterval(() => {
      setShown((previous) =>
        latest.current === previous ? previous : latest.current,
      );
    }, STREAM_FLUSH_MS);
    return () => window.clearInterval(timer);
  }, [streaming]);

  return streaming ? shown : text;
}

/** One loop of the writing indicator's nib + ink animations, in ms. */
const WRITING_LOOP_MS = 1500;

/**
 * Builds the inline "assistant is writing" indicator: a pen nib scribbling
 * over a self-drawing ink stroke. Markdown arrives as raw HTML, so the
 * indicator is created imperatively and appended to the last rendered block —
 * the only way to place it exactly at the end of the typewriter text.
 */
function createWritingIndicator(): HTMLSpanElement {
  const svgNs = "http://www.w3.org/2000/svg";
  const indicator = document.createElement("span");
  indicator.className = "message-writing";
  indicator.setAttribute("aria-hidden", "true");

  const nib = document.createElement("span");
  nib.className = "message-writing-nib";
  const [iconWidth, iconHeight, , , iconPathData] = faPen.icon;
  const nibSvg = document.createElementNS(svgNs, "svg");
  nibSvg.setAttribute("viewBox", `0 0 ${iconWidth} ${iconHeight}`);
  nibSvg.setAttribute("aria-hidden", "true");
  nibSvg.setAttribute("focusable", "false");
  const nibPath = document.createElementNS(svgNs, "path");
  nibPath.setAttribute("fill", "currentColor");
  nibPath.setAttribute(
    "d",
    Array.isArray(iconPathData) ? iconPathData.join(" ") : iconPathData,
  );
  nibSvg.appendChild(nibPath);
  nib.appendChild(nibSvg);

  const ink = document.createElementNS(svgNs, "svg");
  ink.setAttribute("class", "message-writing-ink");
  ink.setAttribute("viewBox", "0 0 18 5");
  ink.setAttribute("aria-hidden", "true");
  const inkPath = document.createElementNS(svgNs, "path");
  inkPath.setAttribute("pathLength", "100");
  inkPath.setAttribute(
    "d",
    "M1 3.4C2.5 1.2 4 4.2 5.6 2.6S8.4 1.4 10 3.2 13.2 4.4 15 2.2 16.6 1.8 17 2.4",
  );
  ink.appendChild(inkPath);

  indicator.append(nib, ink);
  return indicator;
}

/** Block elements the writing indicator may sit inside (deepest wins). */
const WRITING_TAIL_BLOCKS = new Set([
  "P",
  "LI",
  "UL",
  "OL",
  "BLOCKQUOTE",
  "H1",
  "H2",
  "H3",
  "H4",
  "H5",
  "H6",
  "DIV",
  "DETAILS",
]);

/**
 * Deepest block at the end of the rendered markdown that can host an inline
 * indicator (last paragraph, list item or heading). Code, formulas and tables
 * keep their own layout, so the indicator follows them instead of entering.
 */
function writingTailHost(content: HTMLElement): HTMLElement {
  let host = content;
  let child = host.lastElementChild as HTMLElement | null;
  while (child) {
    if (
      !WRITING_TAIL_BLOCKS.has(child.tagName) ||
      child.matches("pre, .code-block-wrapper, .katex-display, table")
    ) {
      break;
    }
    host = child;
    child = host.lastElementChild as HTMLElement | null;
  }
  return host;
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
  backgroundTasks,
  backgroundWaiting,
  skillNames,
  agentTokens,
  sessionId,
  todoActive,
  todosEnabled = true,
}: Props) {
  const { t, locale } = useI18n();
  const isUser = message.role === "user";
  const isAssistant = message.role === "assistant";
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
  const reasoningContent =
    message.reasoning_content ?? embeddedThought.reasoningContent;
  const mainContent = message.reasoning_content
    ? displayContent
    : embeddedThought.mainContent;
  const renderedReasoningContent = reasoningContent
    ? renderMarkdown(md, reasoningContent)
    : "";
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

  // Collapsed-state peek: two lines with fixed jobs, taken from the tail of the
  // reasoning stream. The lead is the newest-but-one unit (the sentence that is
  // being concluded from), the detail the unit that follows it — the fragment
  // still arriving, or the consequence drawn from the lead. Only the tail is
  // scanned: the peek never shows anything older than its own two lines, and
  // re-splitting a whole long stream on every token would be quadratic.
  const reasoningPeek = useMemo(() => {
    const tailRaw =
      reasoningContent.length > 900
        ? reasoningContent.slice(-900)
        : reasoningContent;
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
  }, [reasoningContent]);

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
  const streamedTextRef = useRef("");
  const renderedHtmlRef = useRef("");
  /** What is in the body right now, so a flush can patch only the tail. */
  const mountedBlocksRef = useRef<MountedBubble[]>([]);
  /** The streaming flag the mounted cards were built with (see the rebuild below). */
  const mountedStreamingRef = useRef(false);
  const appliedSkillNamesRef = useRef("");
  const appliedAgentTokensRef = useRef("");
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
  useEffect(() => {
    const messageId = String(message.id);
    retainMessageFigures(messageId);
    return () => deferMessageFigureDisposal(messageId);
  }, [message.id]);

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
    if (htmlChanged || streamingChanged) {
      // The body is written a block at a time while a reply streams: only the
      // tail block can change, so completed blocks keep their nodes — a text
      // selection inside one survives the next token, and a mounted figure card
      // is never swapped back in (an `iframe` card would reload its document).
      // A settle repaints everything instead, because a dynamic figure draws
      // differently once the turn is over.
      if (renderedBlocks && streamingChanged) {
        mountedBlocksRef.current = writeReplyBulk(el, renderedBlocks);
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
      // The user's body never changes, so this runs once per turn.
      if (isUser) {
        try {
          highlightFileMentions(el);
          // Legacy `&path` references, written before the `&`/`@` merge.
          highlightPathRefs(el);
        } catch (error) {
          console.error("Mention highlighting failed", error);
        }
        // A freshly painted body carries no `/skill` or `+agent` spans yet.
        appliedSkillNamesRef.current = "";
        appliedAgentTokensRef.current = "";
      }
      // A reply body is repainted on every streamed token, so the path pass
      // runs with the rebuild: a freshly written tree carries no spans yet.
      else {
        try {
          highlightFilePaths(el);
        } catch (error) {
          console.error("File path highlighting failed", error);
        }
        // A local image placeholder needs the sandbox: one invoke per file,
        // cached so a streamed rebuild never re-reads it.
        try {
          hydrateLocalImages(el);
        } catch (error) {
          console.error("Local image hydration failed", error);
        }
      }
    }

    // Skill names arrive with the `/skill` popup's first load, which can happen
    // after a restored history was already painted — re-run the highlight then.
    // Re-running is safe: `highlightSkillMentions` skips the spans it wrapped.
    if (isUser && skillNames && skillNames.length > 0) {
      const key = skillNames.join("\n");
      if (key !== appliedSkillNamesRef.current) {
        highlightSkillMentions(el, new Set(skillNames));
        appliedSkillNamesRef.current = key;
      }
    }

    // The `+agent` roster is preloaded at startup, so a restored transcript can
    // be highlighted as soon as it is painted; the key guard keeps this cheap
    // on every later commit.
    if (isUser && agentTokens && agentTokens.length > 0) {
      const key = agentTokens.join("\n");
      if (key !== appliedAgentTokensRef.current) {
        highlightAgentMentions(el, new Set(agentTokens));
        appliedAgentTokensRef.current = key;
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

    const current = el.textContent ?? "";
    const previous = streamedTextRef.current;
    streamedTextRef.current = current;

    if (!message.streaming) {
      streamRevealRef.current.base = 0;
      streamRevealRef.current.starts.length = 0;
      return;
    }
    if (!htmlChanged || current.length === 0) return;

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

    const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
    const textNodes: Array<{ node: Text; start: number }> = [];
    let offset = 0;
    while (walker.nextNode()) {
      const node = walker.currentNode as Text;
      textNodes.push({ node, start: offset });
      offset += node.data.length;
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

  return (
    <div
      className={`chat-message-shell ${isUser ? "user" : "assistant"}`}
      onMouseEnter={() => setShowActions(true)}
      // onMouseLeave={() => setShowActions(false)}
    >
      <div className={`chat-message ${isUser ? "user" : "assistant"}`}>
        {/* <div className="message-role">{isUser ? "You" : "Assistant"}</div> */}

        {reasoningContent && (
          <details
            className={`message-reasoning${message.streaming ? " live" : ""}`}
            open={reasoningOpen}
            onToggle={(e) =>
              setReasoningOpen((e.target as HTMLDetailsElement).open)
            }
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
            <div
              className="message-reasoning-content"
              dangerouslySetInnerHTML={{ __html: renderedReasoningContent }}
            />
          </details>
        )}
        {isAssistant && (
          <ToolCallGroup
            toolCalls={message.tool_calls}
            onCancelBackground={onCancelBackground}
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
            const link = target.closest("a");
            if (link) {
              e.preventDefault();
            }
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
              <a
                key={`${att.name}-${i}`}
                className="message-attachment-thumb"
                href={att.data_url}
                target="_blank"
                rel="noopener noreferrer"
                title={mentionDisplayName(att.name)}
              >
                <img src={att.data_url} alt={mentionDisplayName(att.name)} />
              </a>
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
                if (root) void saveAllFigures(root);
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
