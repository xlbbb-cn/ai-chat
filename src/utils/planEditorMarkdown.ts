import MarkdownIt from "markdown-it";
import { escapeHtml } from "./format";
import { parseMessageLink } from "./messageLink";
import { localImageSrc, SAFE_IMAGE_SRC, TRANSPARENT_PIXEL } from "./messageMarkdown";

/**
 * The markdown-it instance the plan review editor renders through.
 *
 * Deliberately NOT the chat renderer (`utils/messageMarkdown.ts::createMarkdown`):
 * that one is terminal output — a fence is wrapped in a `code-block-wrapper`
 * with a copy button and highlight.js spans, a link becomes an inert span, an
 * image becomes a button, `breaks: true` turns every newline into `<br>` and
 * `typographer: true` rewrites quotes. None of that survives being edited and
 * serialized back to Markdown. This instance keeps the source faithful:
 *
 * - raw HTML off, typographer off, `breaks: false` (a newline inside a
 *   paragraph stays a soft break, as CommonMark reads it);
 * - links and images render as elements now, but only as *safe* ones: an
 *   anchor carries its destination in `data-link-href` (never in an `href` the
 *   webview could navigate to), and an image takes its `src` only from the
 *   chat's safe lists (`SAFE_IMAGE_SRC`), from a sandbox data URL for a
 *   workspace path (`localImageSrc` → `utils/planEditorImages.ts`), or keeps
 *   its source in `data-*` as plain alt text. A destination outside the
 *   whitelists is not clickable — and its source still rides along in `data-*`
 *   so an edited block serializes the same `[text](dest)` / `![alt](src)` back;
 * - no KaTeX plugin (`$…$` stays literal) and no highlight.js.
 *
 * What remains is the formatting a plan actually uses: headings, paragraphs,
 * emphasis, links, images, tables, lists, blockquotes, fenced code (a
 * ```mermaid fence is painted as a diagram by `utils/planMermaid.ts`), rules.
 */
export function createPlanMarkdown(): MarkdownIt {
  const instance = new MarkdownIt({
    html: false,
    linkify: false,
    typographer: false,
    breaks: false,
  });

  // Accept every destination at markdown-it's own gate and let the two
  // renderers below decide what becomes a live element. `validateLink`
  // refusing a URL does not leave the text alone: markdown-it still builds the
  // token, with an empty href (`rules_inline/image.mjs`), so the serializer
  // would write `[x]()` / `![alt]()` and the destination would be gone. Safety
  // comes from never emitting a markdown destination as a live attribute.
  instance.validateLink = () => true;

  const rules = instance.renderer.rules;
  rules.link_open = (tokens, idx, options, _env, self) => {
    const token = tokens[idx];
    const href = token.attrGet("href") ?? "";
    const link = parseMessageLink(href);
    // markdown-it's `href` attr is dropped: the webview must never navigate on
    // its own (click, drag). The destination lives in `data-link-href` for
    // the serializer; the whitelisted ones also carry `messageLinkFrom`'s
    // data attributes and the `message-link` class the editor's click handler
    // and the stylesheet look for.
    token.attrs = [["data-link-href", href]];
    if (link) {
      token.attrJoin("class", "plan-rt-link message-link");
      token.attrSet("role", "link");
      token.attrSet("tabindex", "0");
      token.attrSet("data-link-kind", link.kind);
      if (link.kind === "web") token.attrSet("data-link-url", link.url);
      else token.attrSet("data-link-path", link.path);
    }
    return self.renderToken(tokens, idx, options);
  };
  rules.link_close = () => "</a>";

  // `image` is the one markdown rule that emits a live element from text, so
  // its source is vetted here instead of relying on link validation: http(s)
  // and an inline raster render as they stand, a workspace image path becomes
  // a transparent placeholder the layout effect fills from the Rust sandbox
  // (`hydratePlanImages`), and anything else is shown as its alt text — with
  // the source kept in `data-plan-image-src` so the serializer can write the
  // Markdown back.
  rules.image = (tokens, idx, options, _env, self) => {
    const token = tokens[idx];
    const src = token.attrGet("src") ?? "";
    const alt = token.content ?? "";
    if (SAFE_IMAGE_SRC.test(src)) {
      token.attrSet("alt", alt);
      token.attrSet("loading", "lazy");
      token.attrSet("referrerpolicy", "no-referrer");
      token.attrJoin("class", "plan-rt-image");
      // The source the Markdown wrote, for `renderInline` to serialize back.
      token.attrSet("data-plan-image-src", src);
      return self.renderToken(tokens, idx, options);
    }
    const local = localImageSrc(src);
    if (local) {
      return `<img class="plan-rt-image plan-rt-image-local" alt="${escapeHtml(
        alt || local,
      )}" loading="lazy" src="${TRANSPARENT_PIXEL}" data-local-src="${escapeHtml(
        local,
      )}" data-plan-image-src="${escapeHtml(src)}">`;
    }
    return `<span class="plan-rt-image-literal" contenteditable="false" data-plan-image-src="${escapeHtml(
      src,
    )}" data-plan-image-alt="${escapeHtml(alt)}">${escapeHtml(alt || src)}</span>`;
  };

  return instance;
}

/** The shared plan-editor instance (`createPlanMarkdown`). */
export const planMd = createPlanMarkdown();
