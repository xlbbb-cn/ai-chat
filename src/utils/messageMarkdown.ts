import type { MessageContent, TurnUsageMeta } from "../types";
import type { Locale, MessageKey, TranslateVars } from "../i18n";
import { renderMarkdownBlocks, renderMarkdownBlocksCached } from "./markdownBlocks";
import MarkdownIt from "markdown-it";
import "highlight.js/styles/github.css";
import "katex/dist/katex.min.css";
import { katexMathPlugin, isKatexReady, onKatexReady } from "./markdownMath";
import hljs from "./highlight";
import { escapeHtml } from "./format";
import { parseMessageLink } from "./messageLink";
import { useEffect, useState } from "react";
import { t as text } from "../i18n";

// Text-level helpers of a chat message, split out of `components/ChatMessage.tsx`:
// the markdown-it instance and its renderers, local-image sources, attached-file
// stripping, system notes, embedded thought process and the turn-meta formatting.
// No JSX and no component state; `useKatexReady` is the one hook (the KaTeX font
// load is observed once and re-renders whoever renders formulas).

/**
 * Image sources a reply may embed.
 *
 * A markdown image is the one construct that turns text into a live element
 * that fetches something, so it is limited to what cannot reach a local file:
 * http(s) and an inline raster. Anything else is shown as its alt text.
 */
export const SAFE_IMAGE_SRC =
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
export const LOCAL_IMAGE_EXT = /\.(png|jpe?g|gif|webp|bmp|svg|ico|avif)$/i;

/** `src` as a workspace path, or `null` when it is not one. */
export function localImageSrc(src: string): string | null {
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
export const TRANSPARENT_PIXEL =
  "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7";

/**
 * Build the reply renderer.
 *
 * Only a reply is markdown: it may draw (fenced code, KaTeX, a remote image
 * inside the safe source list, a link from `messageLink.ts`). What the user
 * typed is not markdown at all —
 * see `renderPlainText` — so `**bold**`, `# heading` or `![a](b)` stay exactly
 * those characters in the user's own bubble. Raw HTML is off in both cases.
 */
export function createMarkdown(): MarkdownIt {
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

  // Links are only the two destinations `messageLink.ts` accepts: an http(s)
  // address or a `file:` path. `validateLink` is markdown-it's own gate — a
  // destination it refuses never becomes a link token, so `[x](javascript:…)`
  // or a relative `[x](./a)` stays the literal text the model wrote. The
  // anchor carries no `href`: the webview must never navigate on its own
  // (middle click, drag), and a click is answered by the delegated handler
  // that asks the Rust opener, which re-checks the destination.
  // Autolinking stays off: only `[text](url)` is a link, never a bare URL.
  instance.validateLink = (url) => parseMessageLink(url) !== null;
  instance.renderer.rules.link_open = (tokens, idx, options, _env, self) => {
    const token = tokens[idx];
    const link = parseMessageLink(token.attrGet("href") ?? "");
    if (!link) return "<a>";
    token.attrs = [
      ["class", "message-link"],
      ["role", "link"],
      ["tabindex", "0"],
      ["data-link-kind", link.kind],
      link.kind === "web"
        ? ["data-link-url", link.url]
        : ["data-link-path", link.path],
    ];
    return self.renderToken(tokens, idx, options);
  };
  instance.renderer.rules.link_close = () => "</a>";

  // `image` is the one markdown rule that emits a live element from text, so
  // its source is vetted here instead of relying on link validation. A source
  // that is neither a remote URL nor an inline raster may still be a workspace
  // path: it renders as a placeholder the layout effect fills from the Rust
  // sandbox (`hydrateLocalImages`), and falls back to its alt text when the
  // sandbox refuses it.
  // Either way the element is a button in all but name: the transcript caps
  // its height and a click opens the full-window viewer
  // (`components/ImageLightbox.tsx`), so it carries the role and the tab stop
  // that make that reachable from the keyboard.
  instance.renderer.rules.image = (tokens, idx, options, _env, self) => {
    const token = tokens[idx];
    const src = token.attrGet("src") ?? "";
    const alt = token.content ?? "";
    if (SAFE_IMAGE_SRC.test(src)) {
      token.attrSet("alt", alt);
      token.attrSet("loading", "lazy");
      token.attrSet("referrerpolicy", "no-referrer");
      token.attrJoin("class", "message-image");
      token.attrSet("role", "button");
      token.attrSet("tabindex", "0");
      return self.renderToken(tokens, idx, options);
    }
    const local = localImageSrc(src);
    if (local) {
      return `<img class="message-image message-image-local" role="button" tabindex="0" alt="${escapeHtml(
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
export const md = createMarkdown();

/**
 * Flips once when the lazily loaded KaTeX module arrives (see
 * `utils/markdownMath.ts`). Math rendered before that shows the escaped
 * source; this state bumps the render memo so every message re-renders its
 * formulas as real markup the moment the module is in.
 */
export function useKatexReady(): boolean {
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
export function renderMarkdown(instance: MarkdownIt, source: string): string {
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
export function renderPlainText(source: string): string {
  return `<div class="message-plain-text">${escapeHtml(source)}</div>`;
}

/**
 * Render one bubble as the list of top-level blocks it is made of.
 *
 * Same contract as `renderMarkdown`: markdown-it, highlight.js and KaTeX are all
 * driven by the message text, and a throw here must not blank the transcript, so
 * a failure degrades to the escaped literal text as a single block.
 */
export function renderMarkdownBlocksSafe(source: string): string[] {
  try {
    return renderMarkdownBlocks(md, source);
  } catch (error) {
    console.error("Markdown rendering failed", error);
    return [`<pre class="markdown-fallback">${escapeHtml(source)}</pre>`];
  }
}

/**
 * [`renderMarkdownBlocksSafe`] reusing the cached html of every block whose
 * source did not change (`renderMarkdownBlocksCached`). A failure empties the
 * cache: the fallback is one escaped block, and no earlier block's html is
 * known to describe what this source renders to any more.
 */
export function renderMarkdownBlocksCachedSafe(
  source: string,
  cache: Map<string, string>,
): string[] {
  try {
    return renderMarkdownBlocksCached(md, source, cache);
  } catch (error) {
    console.error("Markdown rendering failed", error);
    cache.clear();
    return [`<pre class="markdown-fallback">${escapeHtml(source)}</pre>`];
  }
}

/**
 * Process-wide LRU of rendered block html, shared across bubbles and across
 * session switches (`key` already carries the reference-link stamp, the block
 * source, and a mode tag in `sharedScope`).
 */
const sharedBlockHtmlCache = new Map<string, string>();

/** Test-only: clear the shared block cache. */
export function clearSharedBlockHtmlCache(): void {
  sharedBlockHtmlCache.clear();
}

/**
 * [`renderMarkdownBlocksCachedSafe`] backed by the process-wide block cache:
 * blocks rendered in another bubble, another flow segment, or an earlier visit
 * to this conversation are reused without re-running highlight.js / KaTeX.
 */
export function renderMarkdownBlocksSharedSafe(
  source: string,
  cache: Map<string, string>,
  flags: string,
): string[] {
  try {
    return renderMarkdownBlocksCached(md, source, cache, sharedBlockHtmlCache, flags);
  } catch (error) {
    console.error("Markdown rendering failed", error);
    cache.clear();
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
export const ATTACHED_FILE_BLOCK_RE =
  /<details><summary>Attached File:[^<]*<\/summary>\n\n```[^\n]*\n[\s\S]*?\n```\n<\/details>/g;

export function stripAttachedFileBlocks(text: string): string {
  return text.replace(ATTACHED_FILE_BLOCK_RE, "").trim();
}

/** Extract the textual portion of a multimodal `MessageContent`. */
export function contentToText(content: MessageContent): string {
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
export function splitSystemNotes(text: string): { body: string; notes: string[] } {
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

export function extractEmbeddedThoughtProcess(content: string): {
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
export function formatInjectionTime(createdAtMs: number): string {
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
export function formatTurnMeta(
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
