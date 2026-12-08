/**
 * The pure part of settling a turn: what the notification card says, which
 * steps stay in the transcript, and whether a failed turn is worth persisting.
 *
 * Same rule as `./turnBookkeeping`: nothing here touches React, the backend or
 * the DOM — `App` holds the refs and the setters, this decides. The point is
 * that these three decisions were each written more than once (the foreground
 * turn, its continuation, and the background driver), and the copies agreed
 * only by luck. A user-visible string like a notification title should not have
 * three authors.
 */

import { settleInFlight } from "./toolKinds";
import type { ToolCallEntry } from "./types";

/** How a turn ended, from the point of view of the steps inside it. */
export type SettleEnding = "done" | "error" | "cancelled";

/**
 * The line a settled turn shows on the desktop card.
 *
 * Not the first line of the buffer: a turn that ran in `bypass`/`safety` mode
 * starts with a `[System]` status line, and that is not the reply. The card is
 * often the *only* thing the user sees of a turn — they minimized the window,
 * or switched conversation — so its title has to be the answer.
 *
 * Returns `""` for a turn with no prose at all (a tool-only turn); the caller
 * then shows the card with an empty body rather than inventing a title.
 */
export function notifyTitle(content: string): string {
  return (
    content
      .split("\n")
      .find((line) => line.trim() && !line.trim().startsWith("[System]")) ?? ""
  );
}

/**
 * Close out the steps of a finished turn.
 *
 * A row that is still live when its turn ends must not reach the persisted
 * transcript: reloaded from history it would spin, or sit "queued", forever —
 * the events that would have settled it are gone. `settleInFlight` says what
 * each state becomes; this is the turn-level sweep over all of them.
 */
export function settleToolCalls(
  calls: readonly ToolCallEntry[],
  ending: SettleEnding,
): ToolCallEntry[] {
  return calls.map((entry) => settleInFlight(entry, ending));
}

/**
 * Is a failed turn worth a row?
 *
 * The error text itself is never persisted (it is a UI-only channel, replayed
 * from nothing); what may be worth keeping is the partial work — the prose the
 * model had produced, the reasoning, the steps that did run. A turn that failed
 * before any of that exists leaves no row, and "continue" starts from the user
 * message instead.
 */
export function shouldPersistPartial(
  content: string,
  reasoning: string,
  toolCalls: readonly unknown[],
): boolean {
  return Boolean(content.trim() || reasoning.trim() || toolCalls.length > 0);
}
