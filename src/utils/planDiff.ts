import type MarkdownIt from "markdown-it";

import { renderMarkdownBlocks, splitMarkdownBlocks } from "./markdownBlocks";

/**
 * The plan review diff: what the opened plan changed relative to its previous
 * revision (the newest `.bak.<n>`), as plain data the editor can paint.
 *
 * Pure — no DOM. The editor (`utils/planDiffMarks.ts`) maps these operations
 * onto the rendered blocks: an `added` block gets a green wash, a `removed`
 * block is shown as a red, struck-through ghost where it used to be, and a
 * `changed` block carries an inline character diff (inserted runs green,
 * deleted runs red) computed on the block's *plain text* — the same text a
 * browser's `textContent` of the rendered block reads.
 */

export type DiffSegment = { kind: "equal" | "insert" | "delete"; text: string };

export type BlockOp =
  | { kind: "equal"; index: number }
  | { kind: "changed"; index: number; segments: DiffSegment[] }
  | { kind: "added"; index: number }
  | { kind: "removed"; prevIndex: number; html: string };

/**
 * Text is compared in tokens: one CJK character, one latin word, one
 * whitespace run, or one other character — so a reworded English phrase shows
 * as words instead of a soup of letters, and a Chinese edit as characters.
 */
const TOKEN_RE = /[\u3400-\u9fff\uf900-\ufaff]|[A-Za-z0-9_]+|\s+|[^\s]/g;

/**
 * Above this many DP cells a block's middle is treated as one replaced run:
 * a block is a paragraph or a table, and a rewrite that big is a rewrite, not
 * an edit worth aligning character by character (and the O(n·m) table would
 * stall the open).
 */
const LCS_CELL_LIMIT = 1_000_000;

/** Two blocks in the same gap are "one block rewritten" at this share of
 * common text; below it they are an unrelated deletion and addition. */
export const SAME_BLOCK_THRESHOLD = 0.45;

function tokenize(text: string): string[] {
  return text.match(TOKEN_RE) ?? [];
}

function lcsOps(a: string[], b: string[]): { kind: DiffSegment["kind"]; tokens: string[] }[] {
  const n = a.length;
  const m = b.length;
  // dp[i][j] = LCS length of a[i..] and b[j..], one flat array.
  const stride = m + 1;
  const dp = new Uint32Array((n + 1) * stride);
  for (let i = n - 1; i >= 0; i -= 1) {
    for (let j = m - 1; j >= 0; j -= 1) {
      dp[i * stride + j] =
        a[i] === b[j]
          ? dp[(i + 1) * stride + j + 1] + 1
          : Math.max(dp[(i + 1) * stride + j], dp[i * stride + j + 1]);
    }
  }
  const ops: { kind: DiffSegment["kind"]; tokens: string[] }[] = [];
  let i = 0;
  let j = 0;
  while (i < n && j < m) {
    if (a[i] === b[j]) {
      ops.push({ kind: "equal", tokens: [a[i]] });
      i += 1;
      j += 1;
    } else if (dp[(i + 1) * stride + j] >= dp[i * stride + j + 1]) {
      ops.push({ kind: "delete", tokens: [a[i]] });
      i += 1;
    } else {
      ops.push({ kind: "insert", tokens: [b[j]] });
      j += 1;
    }
  }
  while (i < n) {
    ops.push({ kind: "delete", tokens: [a[i]] });
    i += 1;
  }
  while (j < m) {
    ops.push({ kind: "insert", tokens: [b[j]] });
    j += 1;
  }
  return ops;
}

/**
 * Character/token-level diff of two block texts.
 *
 * The common prefix and suffix are peeled off first (the usual edit touches
 * one clause, not the whole paragraph) and the middle goes through an LCS
 * table. Adjacent operations of the same kind are merged into one segment.
 * The segments always describe both texts: `equal` + `insert` read as
 * `curText`, `equal` + `delete` as `prevText`.
 */
export function inlineDiff(prevText: string, curText: string): DiffSegment[] {
  if (prevText === curText) return prevText === "" ? [] : [{ kind: "equal", text: prevText }];
  const prevTokens = tokenize(prevText);
  const curTokens = tokenize(curText);

  let head = 0;
  const maxHead = Math.min(prevTokens.length, curTokens.length);
  while (head < maxHead && prevTokens[head] === curTokens[head]) head += 1;

  let prevEnd = prevTokens.length;
  let curEnd = curTokens.length;
  while (prevEnd > head && curEnd > head && prevTokens[prevEnd - 1] === curTokens[curEnd - 1]) {
    prevEnd -= 1;
    curEnd -= 1;
  }

  const ops: DiffSegment[] = [];
  const push = (kind: DiffSegment["kind"], tokens: string[]) => {
    if (tokens.length === 0) return;
    const text = tokens.join("");
    const last = ops[ops.length - 1];
    if (last && last.kind === kind) last.text += text;
    else ops.push({ kind, text });
  };

  push("equal", prevTokens.slice(0, head));
  const a = prevTokens.slice(head, prevEnd);
  const b = curTokens.slice(head, curEnd);
  if (a.length === 0 || b.length === 0 || a.length * b.length > LCS_CELL_LIMIT) {
    push("delete", a);
    push("insert", b);
  } else {
    for (const op of lcsOps(a, b)) push(op.kind, op.tokens);
  }
  push("equal", prevTokens.slice(prevEnd));
  return ops;
}

/**
 * The plain text of one Markdown block, as the browser's `textContent` of the
 * rendered block reads it: text tokens and inline code as written, soft
 * breaks and hard breaks as `\n` (markdown-it renders the break as `\n` /
 * `<br>\n`, and the trailing newline is a text node), while a list's
 * bullet/number is CSS and contributes nothing.
 */
export function blockPlainText(md: MarkdownIt, blockMarkdown: string): string {
  const env: Record<string, unknown> = {};
  const tokens = md.parse(blockMarkdown, env);
  let out = "";
  for (const token of tokens) {
    if (token.type === "inline") {
      for (const child of token.children ?? []) {
        if (child.type === "text" || child.type === "code_inline") out += child.content;
        else if (child.type === "softbreak" || child.type === "hardbreak") out += "\n";
      }
    } else if (token.type === "fence" || token.type === "code_block") {
      out += token.content;
    }
  }
  return out;
}

/** Index pairs of the longest common subsequence of two key lists, in order. */
function lcsPairs(a: string[], b: string[]): [number, number][] {
  const n = a.length;
  const m = b.length;
  const stride = m + 1;
  const dp = new Uint32Array((n + 1) * stride);
  for (let i = n - 1; i >= 0; i -= 1) {
    for (let j = m - 1; j >= 0; j -= 1) {
      dp[i * stride + j] =
        a[i] === b[j]
          ? dp[(i + 1) * stride + j + 1] + 1
          : Math.max(dp[(i + 1) * stride + j], dp[i * stride + j + 1]);
    }
  }
  const pairs: [number, number][] = [];
  let i = 0;
  let j = 0;
  while (i < n && j < m) {
    if (a[i] === b[j]) {
      pairs.push([i, j]);
      i += 1;
      j += 1;
    } else if (dp[(i + 1) * stride + j] >= dp[i * stride + j + 1]) {
      i += 1;
    } else {
      j += 1;
    }
  }
  return pairs;
}

function similarity(segments: DiffSegment[], prevText: string, curText: string): number {
  const longest = Math.max(prevText.length, curText.length);
  if (longest === 0) return 1;
  let equal = 0;
  for (const segment of segments) {
    if (segment.kind === "equal") equal += segment.text.length;
  }
  return equal / longest;
}

/**
 * Block-level diff of two plan revisions, as operations over the **current**
 * document's top-level blocks (the same split `splitMarkdownBlocks` gives):
 *
 *  - blocks whose source text matches exactly align through an LCS
 *    (`equal`) — everything the two revisions share stays untouched;
 *  - between two anchors the unmatched previous / current blocks are paired
 *    in order: a pair whose plain texts are mostly the same block is `changed`
 *    with an inline diff, the rest is `removed` (carrying the previous block's
 *    rendered HTML for the ghost) or `added`.
 *
 * The order of the returned operations is document order: a `removed` entry
 * sits where the block used to be (before the next current block).
 */
export function planBlockOps(previous: string, current: string, md: MarkdownIt): BlockOp[] {
  const prevBlocks = splitMarkdownBlocks(md, previous);
  const curBlocks = splitMarkdownBlocks(md, current);
  const prevHtml = renderMarkdownBlocks(md, previous);
  const prevKeys = prevBlocks.map((block) => block.trim());
  const curKeys = curBlocks.map((block) => block.trim());
  const anchors = lcsPairs(prevKeys, curKeys);

  const ops: BlockOp[] = [];
  let pi = 0;
  let ci = 0;
  const removedOp = (prevIndex: number): BlockOp => ({
    kind: "removed",
    prevIndex,
    html: prevHtml[prevIndex] ?? "",
  });

  const emitGap = (prevEnd: number, curEnd: number) => {
    while (pi < prevEnd || ci < curEnd) {
      if (pi < prevEnd && ci < curEnd) {
        const prevText = blockPlainText(md, prevBlocks[pi]);
        const curText = blockPlainText(md, curBlocks[ci]);
        const segments = inlineDiff(prevText, curText);
        if (similarity(segments, prevText, curText) >= SAME_BLOCK_THRESHOLD) {
          ops.push({ kind: "changed", index: ci, segments });
          pi += 1;
          ci += 1;
          continue;
        }
        // Unrelated: the old block was deleted before this new one begins.
        ops.push(removedOp(pi));
        pi += 1;
        continue;
      }
      if (pi < prevEnd) {
        ops.push(removedOp(pi));
        pi += 1;
      } else {
        ops.push({ kind: "added", index: ci });
        ci += 1;
      }
    }
  };

  for (const [prevIndex, curIndex] of anchors) {
    emitGap(prevIndex, curIndex);
    ops.push({ kind: "equal", index: curIndex });
    pi = prevIndex + 1;
    ci = curIndex + 1;
  }
  emitGap(prevBlocks.length, curBlocks.length);
  return ops;
}
