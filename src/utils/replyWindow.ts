/**
 * A long reply, hydrated into the transcript a viewport at a time.
 *
 * `utils/replyBlocks.ts` keeps a *streaming* reply cheap: only the tail block
 * changes per flush. This module is the mount-time counterpart. A 30k-character
 * reply with a dozen code fences is several thousand DOM nodes (highlight.js
 * emits one `<span>` per token), and a history of thirty such replies mounted
 * at once is what made switching sessions stall: every row's markdown, every
 * fence, every formula was built synchronously in one frame, and the browser
 * then had to lay out and paint all of it before the first frame of the new
 * conversation.
 *
 * So a long reply is written **windowed**. Its bubbles are still written in
 * order and keep the shape the stylesheet and the print document rely on, but
 * each top-level block beyond a small head start is first a **slot** — a
 * zero-markup `<div>` that remembers the block's html in a closure, not in the
 * DOM. An `IntersectionObserver` rooted at the transcript scroller queues a
 * slot the moment it comes near the viewport, and a frame callback hydrates
 * the queued blocks within a small budget (`HYDRATE_FRAME_BUDGET`): a fast
 * scroll through a long reply never pays for several fences, formulas and
 * figure cards in one task. The hydrated block is then left in place (so
 * Ctrl+F, selection, export and the figure cards all see the real markup once
 * it has been shown); `content-visibility: auto` on the holder is what keeps
 * the browser from laying out or painting it again once it has scrolled away.
 *
 * Short replies are never windowed: below `WINDOW_MIN_BLOCKS` every block is
 * written whole, and the observer is never created.
 *
 * The imperative ownership is the same as `replyBlocks.ts`: React renders the
 * container empty and never touches its children. The windowed write only
 * ever happens to a *settled* body — while a reply streams its tail is patched
 * by `writeReplyBlocks`, which needs real nodes to compare against.
 */
import type { MountedBubble } from "./replyBlocks";

/** Attribute on a slot or a hydrated holder: the block's index in its bubble. */
const SLOT_ATTR = "data-reply-block";

/**
 * A bubble is windowed only when it has at least this many top-level blocks.
 * Below it every block is written whole: the observer and the per-slot
 * bookkeeping would cost more than the nodes they save.
 */
export const WINDOW_MIN_BLOCKS = 10;

/**
 * Blocks hydrated ahead of the first paint, from the end of the reply
 * downwards. A loaded transcript is pinned to its newest turn, so the last
 * blocks are what the user sees first; hydrating a head start from the top
 * would build the one part of the body that is off screen.
 */
export const WINDOW_HEAD_START = 4;

/**
 * How far outside the viewport a slot is hydrated, in pixels. One screen:
 * a fast scroll must not show a slot for a frame, and the observer fires
 * again as the slot's neighbour approaches, so the margin is never crossed
 * by more than a smooth scroll's momentum.
 */
const WINDOW_MARGIN = 700;

/**
 * Time one animation frame may spend hydrating queued blocks, in milliseconds.
 * A block is one top-level markdown block — usually a paragraph, sometimes a
 * whole code fence or a figure card — so the budget is checked between blocks,
 * never inside one. Four milliseconds leaves the rest of the frame to layout
 * and paint, which is what the scroll is waiting for.
 */
const HYDRATE_FRAME_BUDGET = 4;

/** One windowed bubble: the written shape plus what is in the document now. */
export interface WindowedBubble extends MountedBubble {
  /** Per block: the slot or the hydrated holder standing in the document. */
  cells: HTMLElement[];
  /** Per block: `true` once the real markup has been written. */
  hydrated: boolean[];
}

/**
 * A slot's height before its block is hydrated: an estimate from the block's
 * markup, so a windowed reply keeps roughly the scroll length it will have
 * once it is complete. Without it the slots would be zero-height boxes and the
 * body above the tail would collapse to nothing — the scrollbar would lie
 * and an upward scroll would race the observer.
 *
 * Lines are counted from the block's text (`<br>`, `<li>`, `<p>`, `<pre>`
 * line breaks) and priced at the transcript's line height (14px × 1.65 ≈ 23px;
 * code blocks are taller). Over-estimating is harmless: the slot shrinks to
 * its real height on hydration, and an under-estimate is corrected the same
 * way, so only the scrollbar's exact length is approximate, never the content.
 */
export function estimateBlockHeight(html: string): number {
  const lines =
    (html.match(/<br\s*\/?>|<\/p>|<\/li>|<\/h[1-6]>|<\/tr>|<hr/g) ?? []).length +
    (html.match(/\n/g) ?? []).length;
  const code = html.includes("<pre");
  return Math.max(1, lines) * (code ? 21 : 23) + (code ? 48 : 0);
}

/**
 * Tell the browser how tall a hydrated holder's box is expected to be, for the
 * frames in which `content-visibility: auto` skips its layout. `auto` keeps
 * the last laid-out size once there is one; the estimate is what stands in
 * before that first layout. Without it the stylesheet's small fallback let
 * every holder that was written while still in the observer's margin collapse
 * to one line and jump when it scrolled into view.
 */
function holdIntrinsicEstimate(holder: HTMLElement, html: string): void {
  holder.style.setProperty(
    "contain-intrinsic-size",
    `auto ${estimateBlockHeight(html)}px`,
  );
}

/** Per-body state the observer closes over. */
interface WindowState {
  bubbles: WindowedBubble[];
  observer: IntersectionObserver | null;
  onHydrate: HydrateCallback | null;
  /** Slots the observer has seen, waiting for the frame that hydrates them. */
  queue: HydrationJob[];
  /** The scheduled pump frame, 0 while none is pending. */
  frame: number;
}

interface HydrationJob {
  bubble: WindowedBubble;
  index: number;
}

const states = new WeakMap<HTMLElement, WindowState>();

/**
 * Jobs queued across every body. `App`'s page-anchor follow-up asks this so it
 * knows whether more height changes are still on their way (a prepended page's
 * slots hydrate on later frames).
 */
let queuedHydrations = 0;

/** True while any windowed body still has slots waiting for a frame to hydrate them. */
export function hasPendingWindowHydration(): boolean {
  return queuedHydrations > 0;
}

/**
 * Runs after a block is hydrated, on that block's holder. `ChatMessage` uses
 * it to run the passes a freshly written block always gets: figure and
 * diagram cards, local images, path highlighting. The slot markup is inside
 * the block html, so the card passes find it on the holder as they would on
 * a whole body. A frame's batch arrives as one call.
 */
export type HydrateCallback = (holders: HTMLElement[]) => void;

function requestFrame(callback: () => void): number {
  if (typeof requestAnimationFrame === "function") {
    return requestAnimationFrame(() => callback());
  }
  // Node (the pure unit tests) has no frame clock: a macrotask stands in.
  return setTimeout(callback, 16) as unknown as number;
}

function cancelFrame(handle: number): void {
  if (typeof cancelAnimationFrame === "function") cancelAnimationFrame(handle);
  else clearTimeout(handle as unknown as ReturnType<typeof setTimeout>);
}

/**
 * Shift jobs off `queue` and run each of them, stopping once `budgetMs` has
 * passed (checked after every job: a job is never split). Returns how many ran.
 * Exported for the pure unit test — the DOM half is exercised by the render
 * probe.
 */
export function drainWithinBudget<T>(
  queue: T[],
  run: (job: T) => void,
  now: () => number,
  budgetMs: number = HYDRATE_FRAME_BUDGET,
): number {
  const started = now();
  let done = 0;
  while (queue.length > 0) {
    run(queue.shift() as T);
    done += 1;
    if (now() - started >= budgetMs) break;
  }
  return done;
}

function parseNodes(html: string): DocumentFragment {
  const template = document.createElement("template");
  template.innerHTML = html;
  return template.content;
}

function cell(index: number, hydrated: boolean): HTMLElement {
  const element = document.createElement("div");
  element.className = hydrated ? "reply-block" : "reply-block reply-block-slot";
  element.setAttribute(SLOT_ATTR, String(index));
  return element;
}

/**
 * Hydrate block `index` of `bubble`: its slot is replaced by the real markup.
 * Returns the holder when it hydrated now, `null` when the block was already
 * hydrated (a queue entry can go stale — `hydrateAllBlocks` drains the queue).
 * The card passes are the caller's: a batch runs them once, over every holder
 * it produced.
 */
function hydrateBlock(bubble: WindowedBubble, index: number): HTMLElement | null {
  if (bubble.hydrated[index]) return null;
  const slot = bubble.cells[index];
  const holder = cell(index, true);
  holder.appendChild(parseNodes(bubble.blocks[index]));
  holdIntrinsicEstimate(holder, bubble.blocks[index]);
  slot.replaceWith(holder);
  bubble.cells[index] = holder;
  bubble.hydrated[index] = true;
  return holder;
}

/** Put a seen slot in line for the next hydration frame. */
function queueHydration(state: WindowState, bubble: WindowedBubble, index: number): void {
  state.queue.push({ bubble, index });
  queuedHydrations += 1;
  if (!state.frame) state.frame = requestFrame(() => pumpHydration(state));
}

/** Drop queued jobs (a release, a full hydrate): their frame is cancelled too. */
function dropQueue(state: WindowState): void {
  queuedHydrations -= state.queue.length;
  state.queue.length = 0;
  if (state.frame) {
    cancelFrame(state.frame);
    state.frame = 0;
  }
}

/** Hydrate queued blocks for at most one frame's budget, then yield. */
function pumpHydration(state: WindowState): void {
  state.frame = 0;
  const fresh: HTMLElement[] = [];
  drainWithinBudget(
    state.queue,
    (job) => {
      queuedHydrations -= 1;
      const holder = hydrateBlock(job.bubble, job.index);
      if (holder) fresh.push(holder);
    },
    () => performance.now(),
  );
  if (fresh.length > 0) state.onHydrate?.(fresh);
  if (state.queue.length > 0) {
    state.frame = requestFrame(() => pumpHydration(state));
    return;
  }
  // Every slot hydrated: the observer has nothing left to watch.
  if (state.bubbles.every((bubble) => bubble.hydrated.every(Boolean))) {
    state.observer?.disconnect();
    state.observer = null;
  }
}

/** Hydrate every block of every windowed bubble (print, export, a rebuild). */
export function hydrateAllBlocks(container: HTMLElement): void {
  const state = states.get(container);
  if (!state) return;
  // Whatever the observer queued is hydrated by the loop below as well: its
  // jobs would only revisit blocks that are already filled.
  dropQueue(state);
  const fresh: HTMLElement[] = [];
  for (const bubble of state.bubbles) {
    for (let index = 0; index < bubble.blocks.length; index += 1) {
      const holder = hydrateBlock(bubble, index);
      if (holder) fresh.push(holder);
    }
  }
  // The observer is done with this body: every block is real now.
  state.observer?.disconnect();
  state.observer = null;
  if (fresh.length > 0) state.onHydrate?.(fresh);
}

/** Stop observing a body that is being rebuilt or unmounted. */
export function releaseReplyWindow(container: HTMLElement | null): void {
  if (!container) return;
  const state = states.get(container);
  if (!state) return;
  state.observer?.disconnect();
  state.observer = null;
  dropQueue(state);
  states.delete(container);
}

/**
 * Write every bubble of a settled reply, windowing the long ones.
 *
 * Same contract as `writeReplyBulk`: the container is cleared and the bubbles
 * are written in order; the returned array is what `writeReplyBlocks` needs on
 * the next rebuild. A bubble with fewer than `WINDOW_MIN_BLOCKS` blocks is
 * written whole (its cells are the bubble itself, which is what the passes
 * expect: `writtenReplyBlocks` reads a bubble's child nodes). A longer one
 * gets one cell per block, hydrated from the tail up to `WINDOW_HEAD_START`.
 */
export function writeReplyWindowed(
  container: HTMLElement,
  bubbles: string[][],
  onHydrate?: HydrateCallback,
): MountedBubble[] {
  releaseReplyWindow(container);
  container.textContent = "";
  const written: WindowedBubble[] = bubbles.map((blocks) => {
    const element = document.createElement("div");
    element.className = "reply-bubble";
    container.appendChild(element);
    const windowed = blocks.length >= WINDOW_MIN_BLOCKS;
    const cells: HTMLElement[] = [];
    const hydrated: boolean[] = [];
    const counts: number[] = [];
    for (let index = 0; index < blocks.length; index += 1) {
      if (!windowed) {
        const fragment = parseNodes(blocks[index]);
        counts.push(fragment.childNodes.length);
        element.appendChild(fragment);
        cells.push(element);
        hydrated.push(true);
        continue;
      }
      const tail = index >= blocks.length - WINDOW_HEAD_START;
      const holder = cell(index, tail);
      if (tail) {
        holder.appendChild(parseNodes(blocks[index]));
        holdIntrinsicEstimate(holder, blocks[index]);
      } else {
        // The estimated height keeps the body's scroll length honest until the
        // block is hydrated (`estimateBlockHeight`).
        holder.style.minHeight = `${estimateBlockHeight(blocks[index])}px`;
      }
      element.appendChild(holder);
      cells.push(holder);
      hydrated.push(tail);
      counts.push(1);
    }
    return { element, blocks: [...blocks], counts, cells, hydrated };
  });
  const mounted: MountedBubble[] = written;
  if (!written.some((bubble) => bubble.hydrated.some((h) => !h))) {
    return mounted;
  }
  attachWindowObserver(container, written, onHydrate ?? null);
  return mounted;
}

function attachWindowObserver(
  container: HTMLElement,
  bubbles: WindowedBubble[],
  onHydrate: HydrateCallback | null,
): void {
  const state: WindowState = {
    bubbles,
    observer: null,
    onHydrate,
    queue: [],
    frame: 0,
  };
  states.set(container, state);
  // Rooted at the transcript scroller, so "near the viewport" means what the
  // user can see. Without a root the observer would use the window, which a
  // scrolled transcript is not.
  const root = container.closest(".messages") as HTMLElement | null;
  const observer = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        if (!entry.isIntersecting) continue;
        const target = entry.target as HTMLElement;
        // Stop watching the slot here: the observer only reports it once, and
        // the pump may not reach it for a frame or two.
        observer.unobserve(target);
        const index = Number(target.getAttribute(SLOT_ATTR));
        const bubble = bubbles.find((b) => b.cells[index] === target);
        if (bubble && !bubble.hydrated[index]) {
          queueHydration(state, bubble, index);
        }
      }
    },
    {
      root,
      rootMargin: `${WINDOW_MARGIN}px 0px ${WINDOW_MARGIN}px 0px`,
      threshold: 0,
    },
  );
  for (const bubble of bubbles) {
    for (let index = 0; index < bubble.blocks.length; index += 1) {
      if (!bubble.hydrated[index]) observer.observe(bubble.cells[index]);
    }
  }
  state.observer = observer;
}
