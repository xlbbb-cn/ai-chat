import MarkdownIt from "markdown-it";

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
 * - links, autolinks and images stay the literal Markdown the author typed
 *   (`[t](u)`, `![a](s)`) — the editor has no link/image UI, and literal text
 *   round-trips byte for byte;
 * - no KaTeX plugin (`$…$` stays literal) and no highlight.js.
 *
 * What remains is the formatting a plan actually uses: headings, paragraphs,
 * emphasis, tables, lists, blockquotes, fenced code, rules.
 */
export function createPlanMarkdown(): MarkdownIt {
  const instance = new MarkdownIt({
    html: false,
    linkify: false,
    typographer: false,
    breaks: false,
  });
  instance.disable(["link", "autolink", "image"]);
  return instance;
}

/** The shared plan-editor instance (`createPlanMarkdown`). */
export const planMd = createPlanMarkdown();
