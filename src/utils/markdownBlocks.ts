import type MarkdownIt from "markdown-it";
import type Token from "markdown-it/lib/token.mjs";

/**
 * A reply split into the top-level blocks `markdown-it` itself produced, each
 * rendered on its own.
 *
 * Why a split at all: streaming can only ever change the **last** block of a
 * reply. Markdown is line-oriented, and a line that is still arriving cannot
 * change how an earlier block was read — a finished paragraph stays that
 * paragraph, a closed fence stays code. That is what makes a partial repaint
 * possible: the transcript can swap one small node per flush instead of
 * rewriting the whole message (`utils/replyBlocks.ts`).
 *
 * The boundary comes from `markdown-it`'s own top-level tokens rather than from
 * blank lines in the source: a list, a table, a fenced block, a block quote and
 * a `$$` formula all contain blank-line-like breaks that a hand-written
 * splitter would cut in half. Only a token that *opens* something at level 0
 * (or stands alone — fence, `hr`, math block) starts a block; its children and
 * its closing token follow it.
 *
 * The invariant callers rely on: `blocks.join("") === instance.render(source)`.
 * The renderer rules are all token-local (fence highlighting, image vetting,
 * KaTeX), so rendering a token group on its own produces exactly the markup the
 * whole-document pass would have produced in that position.
 */
export function renderMarkdownBlocks(instance: MarkdownIt, source: string): string[] {
  const env: Record<string, unknown> = {};
  const tokens = instance.parse(source, env);
  const groups: Token[][] = [];
  let current: Token[] | null = null;
  for (const token of tokens) {
    if (token.level === 0 && token.nesting >= 0) {
      current = [token];
      groups.push(current);
    } else if (current) {
      current.push(token);
    } else {
      // A stray closing token (or an inline token without its opener) still
      // has to be rendered: dropping it would silently lose markup.
      current = [token];
      groups.push(current);
    }
  }
  return groups.map((group) => instance.renderer.render(group, instance.options, env));
}
