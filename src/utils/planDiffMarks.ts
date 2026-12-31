import type { BlockOp, DiffSegment } from "./planDiff";

/**
 * Paint the plan diff (`utils/planDiff.ts`) onto the rich-text editor's DOM,
 * and take the paint off again.
 *
 * The editor renders the current plan as Markdown blocks; this module turns
 * the block operations into marks that live *inside* that document:
 *
 *  - `added` block   → class `plan-rt-block-add` (green wash + left rule);
 *  - `changed` block → per-text-node `<span class="plan-rt-add" data-plan-diff="add">`
 *                      around inserted runs and `<del class="plan-rt-del"
 *                      data-plan-diff="del" contenteditable="false">` carrying
 *                      the deleted text at its position; a block whose text is
 *                      unchanged (only the Markdown markup differs) gets
 *                      `plan-rt-block-changed` instead;
 *  - `removed` block → an uneditable ghost `<div class="plan-rt-del-block"
 *                      data-plan-diff="del" contenteditable="false">` with the
 *                      previous block's rendered HTML, inserted where the
 *                      block used to be.
 *
 * Two invariants make this safe next to the block-level source preservation:
 *
 *  1. A wrap never crosses a text node: each overlapping text node slice is
 *     wrapped on its own, so unwrapping restores the exact original markup
 *     (`<strong>ab</strong>`, never `<strong>a</strong><strong>b</strong>`).
 *  2. Every mark is keyed by `data-plan-diff`, and `normalizeBlockHtml`
 *     (used by `serializePlan`) strips them — a block that only carries paint
 *     still compares equal to its snapshot and is written back byte for byte.
 *
 * The marks are a review aid for the opened snapshot: `RichMarkdownEditor` clears
 * them on the first input (`clearDiffMarks`), and the serializer ignores any
 * that are still there.
 */

/** The attribute that marks a node as diff paint rather than content. */
export const DIFF_ATTR = "data-plan-diff";

interface Anchor {
  node: Text;
  offset: number;
}

/** Text nodes of a block that are real content (not already-deleted ghosts). */
function contentTextNodes(block: Element): Text[] {
  const nodes: Text[] = [];
  const walker = document.createTreeWalker(block, NodeFilter.SHOW_TEXT);
  let node = walker.nextNode();
  while (node) {
    const parent = node.parentElement;
    if (!parent?.closest(`[${DIFF_ATTR}="del"]`)) nodes.push(node as Text);
    node = walker.nextNode();
  }
  return nodes;
}

function contentText(block: Element): string {
  return contentTextNodes(block)
    .map((node) => node.data)
    .join("");
}

/**
 * Map an offset in the block's content text to a DOM anchor. `start` biases
 * a boundary to the following node (so a wrap that starts right after an
 * inserted `<del>` begins after it), `end` biases it to the previous node.
 */
function locate(nodes: Text[], offset: number, bias: "start" | "end"): Anchor | null {
  if (nodes.length === 0) return null;
  let remaining = Math.max(0, offset);
  for (const node of nodes) {
    const length = node.data.length;
    if (bias === "start" ? remaining < length : remaining <= length) {
      return { node, offset: Math.min(remaining, length) };
    }
    remaining -= length;
  }
  const last = nodes[nodes.length - 1];
  return { node: last, offset: last.data.length };
}

/** Wrap `[start, end)` of the block's content text in `plan-rt-add` spans,
 * one per text node slice — never splitting an element. */
function wrapTextRange(block: Element, start: number, end: number): boolean {
  if (end <= start) return false;
  const nodes = contentTextNodes(block);
  let offset = 0;
  let wrapped = false;
  for (const node of nodes) {
    const nodeStart = offset;
    const nodeEnd = offset + node.data.length;
    offset = nodeEnd;
    if (nodeEnd <= start || nodeStart >= end) continue;
    const localStart = Math.max(0, start - nodeStart);
    const localEnd = Math.min(node.data.length, end - nodeStart);
    if (localEnd <= localStart) continue;
    let target = node;
    if (localStart > 0) target = node.splitText(localStart);
    if (localEnd - localStart < target.data.length) target.splitText(localEnd - localStart);
    const span = document.createElement("span");
    span.className = "plan-rt-add";
    span.setAttribute(DIFF_ATTR, "add");
    target.parentNode?.insertBefore(span, target);
    span.appendChild(target);
    wrapped = true;
  }
  return wrapped;
}

/** Insert the struck-through deleted text at a content-text offset. */
function insertDeleted(block: Element, at: number, text: string): boolean {
  if (!text) return false;
  const anchor = locate(contentTextNodes(block), at, "start");
  if (!anchor) return false;
  const del = document.createElement("del");
  del.className = "plan-rt-del";
  del.setAttribute(DIFF_ATTR, "del");
  del.contentEditable = "false";
  del.textContent = text;
  const range = document.createRange();
  range.setStart(anchor.node, anchor.offset);
  range.collapse(true);
  range.insertNode(del);
  return true;
}

/**
 * Paint one `changed` block's inline segments. `false` when the block's DOM
 * text does not match the segments' target (the tokens and the DOM disagree —
 * callers fall back to a whole-block mark) or when there is nothing to paint
 * (a markup-only change).
 */
function applyInlineSegments(block: Element, segments: readonly DiffSegment[]): boolean {
  const target = segments
    .filter((segment) => segment.kind !== "delete")
    .map((segment) => segment.text)
    .join("");
  if (contentText(block) !== target) return false;

  const wraps: { start: number; end: number }[] = [];
  const dels: { at: number; text: string }[] = [];
  let pos = 0;
  let hasDifference = false;
  for (const segment of segments) {
    const length = segment.text.length;
    if (segment.kind === "equal") {
      pos += length;
    } else if (segment.kind === "insert") {
      if (length > 0) {
        wraps.push({ start: pos, end: pos + length });
        hasDifference = true;
      }
      pos += length;
    } else if (length > 0) {
      dels.push({ at: pos, text: segment.text });
      hasDifference = true;
    }
  }
  if (!hasDifference) return false;

  const mutations: { pos: number; order: number; kind: "wrap" | "del"; index: number }[] = [];
  wraps.forEach((wrap, index) =>
    mutations.push({ pos: wrap.start, order: 1, kind: "wrap", index }),
  );
  dels.forEach((del, index) => mutations.push({ pos: del.at, order: 0, kind: "del", index }));
  // Back to front: a mutation later in the text cannot move an anchor it did
  // not touch. At the same offset the deletion goes in first, so the red
  // strike sits outside the green run that replaces it.
  mutations.sort((a, b) => b.pos - a.pos || a.order - b.order);

  let marked = false;
  for (const mutation of mutations) {
    if (mutation.kind === "del") {
      const del = dels[mutation.index];
      if (insertDeleted(block, del.at, del.text)) marked = true;
    } else {
      const wrap = wraps[mutation.index];
      if (wrapTextRange(block, wrap.start, wrap.end)) marked = true;
    }
  }
  return marked;
}

/**
 * Paint `ops` (from `planBlockOps`) onto the editable root whose children are
 * the current plan's rendered blocks, in block index order. Returns whether
 * anything was painted.
 */
export function applyDiffMarks(root: HTMLElement, ops: readonly BlockOp[]): boolean {
  const blocks = Array.from(root.children) as HTMLElement[];
  let applied = false;
  // Where the next `removed` ghost goes: before the block after the last one
  // this pass consumed.
  let cursor = 0;
  for (const op of ops) {
    if (op.kind === "removed") {
      const ghost = document.createElement("div");
      ghost.className = "plan-rt-del-block";
      ghost.setAttribute(DIFF_ATTR, "del");
      ghost.contentEditable = "false";
      ghost.innerHTML = op.html;
      root.insertBefore(ghost, blocks[cursor] ?? null);
      applied = true;
      continue;
    }
    const block = blocks[op.index];
    cursor = op.index + 1;
    if (!block) continue;
    if (op.kind === "added") {
      block.classList.add("plan-rt-block-add");
      applied = true;
    } else if (op.kind === "changed") {
      if (applyInlineSegments(block, op.segments)) applied = true;
      else {
        block.classList.add("plan-rt-block-changed");
        applied = true;
      }
    }
  }
  return applied;
}

/**
 * Remove every diff mark from the document: unwrap the green spans, drop the
 * red inline strikes and ghost blocks, take the block classes off. Returns
 * whether there was anything to clear.
 */
export function clearDiffMarks(root: HTMLElement): boolean {
  const marks = Array.from(root.querySelectorAll(`[${DIFF_ATTR}]`));
  if (marks.length === 0) return false;
  for (const mark of marks) {
    if (mark.getAttribute(DIFF_ATTR) === "add") {
      const parent = mark.parentNode;
      if (!parent) continue;
      while (mark.firstChild) parent.insertBefore(mark.firstChild, mark);
      parent.removeChild(mark);
    } else {
      mark.remove();
    }
  }
  root.querySelectorAll(".plan-rt-block-add, .plan-rt-block-changed").forEach((block) => {
    block.classList.remove("plan-rt-block-add", "plan-rt-block-changed");
  });
  return true;
}

/** `utils/messageMarkdown.ts`'s 1×1 transparent GIF (same value; kept local so
 * the serializer does not pull the chat renderer and its CSS into its graph). */
const TRANSPARENT_PIXEL =
  "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7";

/**
 * The block's markup as if the diff marks had never been painted — the
 * comparison key `serializePlan` uses against the snapshot taken at load, so
 * a block that only carries paint is still written back byte for byte.
 */
export function normalizeBlockHtml(block: Element): string {
  const clone = block.cloneNode(true) as Element;
  clone.querySelectorAll(`[${DIFF_ATTR}="del"]`).forEach((node) => node.remove());
  clone.querySelectorAll(`[${DIFF_ATTR}="add"]`).forEach((node) => {
    const parent = node.parentNode;
    if (!parent) return;
    while (node.firstChild) parent.insertBefore(node.firstChild, node);
    parent.removeChild(node);
  });
  clone.classList.remove("plan-rt-block-add", "plan-rt-block-changed");

  // Editor-drawn chrome is not content either: the mermaid block's view and
  // source toggle, the hydrated data URL of a workspace image (`planMermaid.ts`,
  // `planEditorImages.ts`). Peeled off so an untouched block still compares
  // equal to its load snapshot and is written back byte for byte.
  clone
    .querySelectorAll("[data-plan-mermaid-view], .plan-rt-mermaid-toggle")
    .forEach((node) => node.remove());
  if (clone.hasAttribute("data-plan-mermaid")) {
    clone.removeAttribute("data-plan-mermaid");
    clone.removeAttribute("data-mode");
    clone.classList.remove("plan-rt-mermaid");
    clone
      .querySelectorAll("code[contenteditable]")
      .forEach((code) => code.removeAttribute("contenteditable"));
  }
  clone.querySelectorAll("img.plan-rt-image-local").forEach((img) => {
    // The placeholder src the markdown renderer wrote, before hydration.
    img.setAttribute("src", TRANSPARENT_PIXEL);
    img.removeAttribute("data-hydrated");
  });

  if (clone.getAttribute("class") === "") clone.removeAttribute("class");
  return clone.outerHTML;
}
