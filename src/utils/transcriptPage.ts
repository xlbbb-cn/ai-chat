/**
 * How much of a conversation the chat view holds, and how a re-read folds into
 * it.
 *
 * The transcript is read in pages now. A whole conversation used to be read at
 * once and kept in `messages` because that array *was* the model's context: a
 * partial read would have silently cut what the assistant remembers. It is not
 * any more — `chat_completion` takes the id of the user row the turn ends at
 * and reads the conversation itself (`src-tauri/src/turn_context.rs`), so the
 * window no longer carries the context and no longer has to be the whole
 * history.
 *
 * That matters because mounting is expensive. Every row is a `ChatMessage` —
 * markdown-it, highlight.js and KaTeX in a `useMemo` — plus its DOM, and a
 * 200-turn history measured ~382,000 nodes and ~19 s of mounting, ~13 s of it
 * blocking the main thread, for content the reader mostly never opens. So the
 * view opens with the newest page, asks for one more page whenever the reader
 * comes within a screenful of the top edge, and keeps only what was visited.
 *
 * The sizes below are the tuning knobs; the DOM work (reading `scrollHeight`
 * before the commit and compensating after it) stays in `App.tsx`, where the
 * scroller lives.
 */
import type { Message } from "../types";

/**
 * Rows the first page holds: a screenful of turns. The backend's own default
 * for `load_session_messages_page` is the same number.
 */
export const TRANSCRIPT_TAIL_ROWS = 12;

/**
 * Rows each reach of the top edge adds — about four turns, ~50–90 ms to mount.
 *
 * Measured at 10 rows: ~150 ms at the top of a long conversation. Smaller pages
 * cost less per gesture and are why reading upwards stays responsive.
 */
export const TRANSCRIPT_PAGE_ROWS = 8;

/**
 * The floor of the prefetch margin (px).
 *
 * The margin itself is one screenful (`clientHeight`, at least this): the page
 * has to be *fetched and mounted while the reader is still scrolling*, not when
 * the scroll has already hit the top and stops there waiting. Reading it out of
 * the scroller keeps the two in step on any window size.
 */
export const TRANSCRIPT_EDGE_PX = 320;

/**
 * Fold a freshly read newest page into the mounted window, by stored row id.
 *
 * `history-changed` reports rows this window did not write (a plugin, another
 * window, a turn the backend settled), and the page it re-reads overlaps rows
 * the window already holds: a row can be written twice (the provisional
 * terminal row is upserted by the turn's own save), so the page is the truth
 * for every id it carries. A live row has no `dbId` yet — the user row of a
 * turn that is still streaming — and belongs at the end whatever the page says.
 *
 * A row the window already shows **keeps its `Message.id`**: `recordsToMessages`
 * mints a fresh uuid on every read, and that id is the React key *and* what
 * `pendingRetryMessageId` points at — a new one would remount the row
 * (re-rendering its markdown and resetting its reply window) and silently drop
 * the retry affordance of a failed turn, for a row that usually did not change.
 */
export function mergeTranscriptTail(
  window: Message[],
  page: Message[],
): Message[] {
  if (page.length === 0) return window;
  const stored = new Set<number>();
  const known = new Map<number, string>();
  for (const message of page) {
    if (message.dbId !== undefined) stored.add(message.dbId);
  }
  const keptStored: Message[] = [];
  const keptLive: Message[] = [];
  for (const message of window) {
    if (message.dbId === undefined) {
      keptLive.push(message);
    } else if (!stored.has(message.dbId)) {
      keptStored.push(message);
    } else {
      known.set(message.dbId, message.id);
    }
  }
  // Row ids grow with the conversation, so sorting restores the order even if a
  // live save landed a row after the page was read.
  for (const fresh of page) {
    const id = fresh.dbId === undefined ? undefined : known.get(fresh.dbId);
    keptStored.push(id === undefined ? fresh : { ...fresh, id });
  }
  keptStored.sort((left, right) => (left.dbId ?? 0) - (right.dbId ?? 0));
  return [...keptStored, ...keptLive];
}
