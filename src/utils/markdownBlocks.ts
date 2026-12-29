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
function groupTopLevelTokens(tokens: Token[]): Token[][] {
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
  return groups;
}

export function renderMarkdownBlocks(instance: MarkdownIt, source: string): string[] {
  const env: Record<string, unknown> = {};
  const tokens = instance.parse(source, env);
  return groupTopLevelTokens(tokens).map((group) =>
    instance.renderer.render(group, instance.options, env),
  );
}

/**
 * Split a Markdown source into the original text of its top-level blocks —
 * the exact lines each block occupies, cut at `markdown-it`'s own token `map`
 * (the same grouping [`renderMarkdownBlocks`] renders).
 *
 * The rich-text editor (`components/RichMarkdownEditor.tsx`) renders a document once
 * and remembers these slices: a block the user did not touch is written back
 * from here byte for byte, so the feedback diff only carries what changed.
 * `blocks.length` always equals the number of top-level elements
 * `instance.render(source)` produces (both walk the same token stream); each
 * slice is the block's own lines, without the blank lines between blocks.
 */
export function splitMarkdownBlocks(instance: MarkdownIt, source: string): string[] {
  const env: Record<string, unknown> = {};
  const tokens = instance.parse(source, env);
  const lines = source.split("\n");
  return groupTopLevelTokens(tokens).map((group) => {
    const map = group[0]?.map;
    if (!map) return "";
    const slice = lines.slice(map[0], map[1]);
    // A list's token map runs to the blank line after it (markdown-it counts
    // the separator as part of the block); those empty lines belong to the
    // gap between blocks, not to the block's own source.
    while (slice.length > 0 && slice[slice.length - 1].trim() === "") slice.pop();
    return slice.join("\n");
  });
}
