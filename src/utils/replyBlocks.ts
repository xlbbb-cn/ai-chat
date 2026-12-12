/**
 * The reply body, written into the transcript a block at a time.
 *
 * The body is owned imperatively (`ChatMessage.tsx` renders the container empty
 * and writes into it from a layout effect), because the markdown subtree has to
 * be committed outside React to survive a token rate far above the frame rate.
 * Rewriting all of it on every flush cost 1–7.5 ms per commit at 4k–30k
 * characters, and — worse than the milliseconds — it re-created every node:
 * text selection inside a still-streaming reply was impossible, a mounted
 * figure card had to be swapped back in on every flush, and a live `iframe`
 * reloaded its document each time.
 *
 * So the body keeps the shape it always had — one `.reply-bubble` per bubble,
 * the bubble's blocks as its *direct children*, no extra wrappers, no stylesheet
 * change — and only the nodes that changed are replaced. While streaming that is
 * the tail block, which is the whole point of `utils/markdownBlocks.ts`.
 *
 * Everything here is plain DOM and knows nothing about React, markdown or
 * figures, which is what lets `.data/scripts/blocks-probe.ps1` drive a few
 * hundred flushes through it and compare the result with a wholesale write.
 */

/** One written bubble: its element, the html of each block, and the node count each produced. */
export interface MountedBubble {
  element: HTMLElement;
  blocks: string[];
  /** Top-level nodes each block of `blocks` produced (a block is usually one, but need not be). */
  counts: number[];
}

/**
 * The top-level elements a write put in the document, in document order.
 *
 * `previous` is what the caller held before the write and `next` what it holds
 * after it. A bulk write replaced every bubble, so every bubble's blocks count;
 * a tail write re-appended only the blocks from the first one that changed,
 * and the nodes before them are the ones it kept. A body that did not change
 * gives `[]`.
 *
 * This is the scope for a pass over freshly written markup (path
 * highlighting, the reveal spans). A kept block's text cannot change while a
 * reply streams, so a pass that already visited it has nothing left to find —
 * and the body of a long reply is not walked again on every token.
 */
export function writtenReplyBlocks(
  previous: MountedBubble[],
  next: MountedBubble[],
): HTMLElement[] {
  const written: HTMLElement[] = [];
  for (let index = 0; index < next.length; index += 1) {
    const bubble = next[index];
    const before = previous[index];
    if (before === bubble) continue;
    const nodes = Array.from(bubble.element.childNodes);
    let offset = 0;
    if (before && before.element === bubble.element) {
      // A tail write: the blocks it kept are the shared prefix.
      const shared = Math.min(before.blocks.length, bubble.blocks.length);
      let first = 0;
      while (first < shared && before.blocks[first] === bubble.blocks[first]) {
        first += 1;
      }
      for (let block = 0; block < first; block += 1) offset += before.counts[block];
    }
    for (const node of nodes.slice(offset)) {
      // Whitespace between two blocks is a top-level text node; it is not a
      // scope for anything, and the offset above already counts it.
      if (node.nodeType === 1) written.push(node as HTMLElement);
    }
  }
  return written;
}

/** Parse an html string into nodes without a layout (a `<template>` never renders). */
function parseNodes(html: string): DocumentFragment {
  const template = document.createElement("template");
  template.innerHTML = html;
  return template.content;
}

/**
 * Write every bubble from scratch.
 *
 * Used for the first paint, after a settle (dynamic figures are rebuilt with
 * the finished flag), and whenever the change is not confined to the tail.
 */
export function writeReplyBulk(container: HTMLElement, bubbles: string[][]): MountedBubble[] {
  container.textContent = "";
  return bubbles.map((blocks) => {
    const element = document.createElement("div");
    element.className = "reply-bubble";
    container.appendChild(element);
    const counts: number[] = [];
    for (const html of blocks) {
      const fragment = parseNodes(html);
      counts.push(fragment.childNodes.length);
      element.appendChild(fragment);
    }
    return { element, blocks: [...blocks], counts };
  });
}

/**
 * Rewrite only the tail of the body, and only the tail of the last bubble.
 *
 * Returns `null` when the change cannot be expressed as a tail write — a bubble
 * appeared or vanished, a block in the middle changed, or blocks were merged.
 * The caller then takes the wholesale path; this is the reply being rewritten
 * (edit, retry, reload), not a stream advancing.
 */
export function writeReplyTail(
  bubbles: string[][],
  mounted: MountedBubble[],
): MountedBubble[] | null {
  if (mounted.length === 0 || bubbles.length !== mounted.length) return null;

  const last = bubbles.length - 1;
  // Every bubble but the last must be untouched: a bubble boundary is a `¶`
  // marker, and text arriving never rewrites one that has already closed.
  for (let index = 0; index < last; index += 1) {
    const written = mounted[index].blocks;
    const next = bubbles[index];
    if (written.length !== next.length) return null;
    for (let block = 0; block < next.length; block += 1) {
      if (written[block] !== next[block]) return null;
    }
  }

  const state = mounted[last];
  const blocks = bubbles[last];
  let first = 0;
  const shared = Math.min(blocks.length, state.blocks.length);
  while (first < shared && blocks[first] === state.blocks[first]) first += 1;

  // Nothing changed at all.
  if (first === blocks.length && first === state.blocks.length) return mounted;
  // A block that is not the last written one changed, or blocks disappeared
  // (a partial construct was re-read as a whole — `| a |` becoming a table).
  if (first < state.blocks.length - 1) return null;

  // Everything from `first` on is re-appended: that is one block on the
  // ordinary flush, and the step from "tail block grew" to "tail block done,
  // next one started".
  let offset = 0;
  for (let index = 0; index < first; index += 1) offset += state.counts[index];
  while (state.element.childNodes.length > offset) {
    state.element.removeChild(state.element.lastChild as Node);
  }
  const blocksKept = state.blocks.slice(0, first);
  const countsKept = state.counts.slice(0, first);
  for (let index = first; index < blocks.length; index += 1) {
    const fragment = parseNodes(blocks[index]);
    countsKept.push(fragment.childNodes.length);
    blocksKept.push(blocks[index]);
    state.element.appendChild(fragment);
  }
  return [
    ...mounted.slice(0, last),
    { element: state.element, blocks: blocksKept, counts: countsKept },
  ];
}

/**
 * Write the body, taking the cheap path whenever it is available.
 *
 * Returns the state the next call needs, so the caller keeps it in a ref and
 * never has to inspect the DOM to decide what changed.
 */
export function writeReplyBlocks(
  container: HTMLElement,
  bubbles: string[][],
  mounted: MountedBubble[],
): MountedBubble[] {
  const tail = mounted.length > 0 ? writeReplyTail(bubbles, mounted) : null;
  return tail ?? writeReplyBulk(container, bubbles);
}
