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
 * [`renderMarkdownBlocks`] with a per-block cache: the html of every group whose
 * own source slice did not change is reused instead of rendered again.
 *
 * This is what keeps a long reply's 110ms flush cheap. `markdown-it`'s parse
 * still runs over the whole bubble, but the expensive half — rendering a group,
 * which highlights every fence with highlight.js and typesets every formula
 * with KaTeX — runs only for the block that actually changed (during a stream:
 * the last one).
 *
 * `cache` maps block source → html and is rewritten to hold exactly the blocks
 * of this pass, so a block that disappeared does not linger in it. A key also
 * carries the document's link-reference definitions (`env.references`):
 * `[text][ref]` renders as a link only because `[ref]: url` exists in some other
 * block, so once a document has references a block's html is not a function of
 * its own slice alone.
 */
export function renderMarkdownBlocksCached(
  instance: MarkdownIt,
  source: string,
  cache: Map<string, string>,
  shared?: Map<string, string>,
  sharedScope = "",
): string[] {
  const env: Record<string, unknown> = {};
  const tokens = instance.parse(source, env);
  const lines = source.split("\n");
  const references = (env.references ?? null) as Record<string, { href?: string }> | null;
  const stamp = references
    ? Object.keys(references)
        .map((label) => `${label}\u0000${references[label]?.href ?? ""}`)
        .join("\u0001")
    : "";
  const previous = new Map(cache);
  cache.clear();
  return groupTopLevelTokens(tokens).map((group) => {
    const map = group[0]?.map;
    const key =
      map && map[1] !== undefined
        ? `${stamp}\u0002${lines.slice(map[0], map[1]).join("\n")}`
        : "";
    const sharedKey = shared && key !== "" ? `${sharedScope}\u0003${key}` : "";
    if (key !== "") {
      const hit = previous.get(key) ?? (sharedKey ? shared?.get(sharedKey) : undefined);
      if (hit !== undefined) {
        cache.set(key, hit);
        return hit;
      }
    }
    const html = instance.renderer.render(group, instance.options, env);
    if (key !== "") {
      cache.set(key, html);
      if (shared && sharedKey && !shared.has(sharedKey)) {
        shared.set(sharedKey, html);
        // Bound the process-wide store so long sessions do not grow it forever.
        while (shared.size > 4_000) {
          const oldest = shared.keys().next();
          if (oldest.done) break;
          shared.delete(oldest.value);
        }
      }
    }
    return html;
  });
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
